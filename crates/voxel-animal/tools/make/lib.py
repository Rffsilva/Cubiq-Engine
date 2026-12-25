"""Shapes made ready for pack.py: closed, rounded, a unit long, with joints and weights."""
import sys; sys.path.insert(0,'/home/user/t-creatures')
import numpy as np, trimesh, fast_simplification
from scipy.spatial import cKDTree
from scipy import ndimage, sparse
from scipy.sparse.csgraph import dijkstra
from skimage.measure import marching_cubes
from thumb import tri, shot
from PIL import Image, ImageDraw

def weld(V,F,tol=1e-5):
    V=np.asarray(V,float); s=np.ptp(V,0).max()*tol
    _,i,j=np.unique(np.round(V/s).astype(np.int64),axis=0,return_index=True,return_inverse=True)
    F=j.ravel()[F]; F=F[(F[:,0]!=F[:,1])&(F[:,1]!=F[:,2])&(F[:,0]!=F[:,2])]
    return V[i],F
def loop(V,F,n):
    return trimesh.remesh.subdivide_loop(V,F,iterations=n) if n else (V,F)
def split(V,F):
    m=trimesh.Trimesh(V,F,process=False)
    return [(np.array(c.vertices),np.array(c.faces)) for c in m.split(only_watertight=False)]

class Field:
    """Distances on a grid, below 0 inside."""
    def __init__(s,lo,hi,h):
        s.h=h; s.lo=np.array(lo,float); s.n=np.ceil((np.array(hi)-s.lo)/h).astype(int)+1; s.d=np.full(s.n,1.0,np.float32)
        s.x,s.y,s.z=[s.lo[k]+h*np.arange(s.n[k]) for k in range(3)]
    def of(s,V,F,band=6,thick=0.0,sheet=False):
        """The distance to a mesh; a sheet is thickened."""
        m=trimesh.Trimesh(V,F,process=False)
        n=int(min(3e6,max(2e5,m.area/(s.h*0.4)**2)))
        A=m.area_faces; r=np.random.default_rng(1); i=r.choice(len(F),n,p=A/A.sum()); a,b=r.random(n),r.random(n); k=a+b>1; a[k]=1-a[k]; b[k]=1-b[k]
        T=V[F[i]]; P=T[:,0]+a[:,None]*(T[:,1]-T[:,0])+b[:,None]*(T[:,2]-T[:,0]); N=m.face_normals[i]
        g=np.zeros(s.n,bool); q=np.round((P-s.lo)/s.h).astype(int); q=np.clip(q,0,s.n-1); g[tuple(q.T)]=1
        near=ndimage.binary_dilation(g,iterations=band if not sheet else band+int(thick/s.h)); I=np.argwhere(near); X=s.lo+I*s.h
        dd,j=cKDTree(P).query(X,workers=4)
        d=np.full(s.n,1.0,np.float32)
        if sheet: d[near]=dd-thick; return d
        ins=s.inside(V,F)
        # nearly on the skin: the side comes from the normal
        flat=np.einsum('ij,ij->i',X-P[j],N[j]); sg=np.where(ins[near],-1.0,1.0); v=dd*sg
        c=np.abs(flat)<s.h*0.6; v[c&(dd<s.h*1.0)]=flat[c&(dd<s.h*1.0)]
        d[ins]=-1.0; d[near]=v; return d-thick
    def inside(s,V,F):
        vote=np.zeros(s.n,np.int8)
        for ax in range(3):
            o=[k for k in range(3) if k!=ax]; P=(V-s.lo)/s.h; T=P[F]; cnt=np.zeros(s.n,np.int32); cnt=np.moveaxis(cnt,ax,2)
            e=np.array([1.3e-4,2.7e-4])
            for t in T:
                u=t[:,o]+e; lo=np.maximum(np.ceil(u.min(0)).astype(int),0); hi=np.minimum(np.floor(u.max(0)).astype(int),np.array([s.n[o[0]]-1,s.n[o[1]]-1]))
                if (hi<lo).any(): continue
                a,b=np.meshgrid(np.arange(lo[0],hi[0]+1),np.arange(lo[1],hi[1]+1),indexing='ij')
                D=(u[1,1]-u[2,1])*(u[0,0]-u[2,0])+(u[2,0]-u[1,0])*(u[0,1]-u[2,1])
                if abs(D)<1e-12: continue
                w0=((u[1,1]-u[2,1])*(a-u[2,0])+(u[2,0]-u[1,0])*(b-u[2,1]))/D; w1=((u[2,1]-u[0,1])*(a-u[2,0])+(u[0,0]-u[2,0])*(b-u[2,1]))/D; w2=1-w0-w1
                m=(w0>=0)&(w1>=0)&(w2>=0)
                if not m.any(): continue
                z=(w0*t[0,ax]+w1*t[1,ax]+w2*t[2,ax])[m]; k=np.clip(np.ceil(z).astype(int),0,s.n[ax]-1)
                np.add.at(cnt,(a[m],b[m],k),1 if D>0 else -1)
            wind=np.cumsum(cnt,2); vote+=np.moveaxis(wind!=0,2,ax).astype(np.int8)
        return vote>=2
    # shapes: distances on the whole grid
    def grid(s): return s.x[:,None,None],s.y[None,:,None],s.z[None,None,:]
    def ball(s,c,r):
        x,y,z=s.grid(); r=np.broadcast_to(r,3); q=np.sqrt(((x-c[0])/r[0])**2+((y-c[1])/r[1])**2+((z-c[2])/r[2])**2); g=np.sqrt(((x-c[0])/r[0]**2)**2+((y-c[1])/r[1]**2)**2+((z-c[2])/r[2]**2)**2)
        return (q*(q-1)/np.maximum(g,1e-6)).astype(np.float32)
    def tube(s,P,R,flat=None):
        """Round line through points; flat scales z about the line."""
        x,y,z=s.grid(); out=np.full(s.n,1.0,np.float32); P=np.array(P,float); R=np.broadcast_to(R,len(P))
        for a,b,ra,rb in zip(P[:-1],P[1:],R[:-1],R[1:]):
            v=b-a; t=np.clip(((x-a[0])*v[0]+(y-a[1])*v[1]+(z-a[2])*v[2])/(v@v),0,1)
            d=np.sqrt((x-a[0]-t*v[0])**2+(y-a[1]-t*v[1])**2+(z-a[2]-t*v[2])**2)-(ra+(rb-ra)*t); out=np.minimum(out,d)
        return out.astype(np.float32)
    def add(s,d,k=0.0): s.d=smin(s.d,d,k); return s
    def cut(s,d,k=0.0): s.d=-smin(-s.d,d,k); return s
    def mesh(s,faces,even=4,keep=1):
        d=np.pad(s.d,1,constant_values=1.0); d=np.clip(d,-6*s.h,6*s.h)
        v,f,_,_=marching_cubes(d,0.0); v=(v-1)*s.h+s.lo; f=f[:,::-1]
        m=trimesh.Trimesh(v,f,process=True); c=sorted(m.split(only_watertight=False),key=lambda c:-len(c.faces))[:keep]
        m=trimesh.util.concatenate(c); 
        if m.volume<0: m.invert()
        if even: trimesh.smoothing.filter_taubin(m,iterations=even)
        v,f=fast_simplification.simplify(np.array(m.vertices,np.float32),np.array(m.faces),target_count=faces,agg=4)
        return np.array(v,float),np.array(f)
def smin(a,b,k):
    if k<=0: return np.minimum(a,b)
    h=np.maximum(k-np.abs(a-b),0)/k; return np.minimum(a,b)-h*h*k*0.25
def closed(V,F):
    e=np.concatenate([F[:,[0,1]],F[:,[1,2]],F[:,[2,0]]]); s=np.where(e[:,0]<e[:,1],1,-1); e=np.sort(e,1); u,i=np.unique(e,axis=0,return_inverse=True)
    return (np.bincount(i.ravel(),s)==0).all()
def mid(V): return (V.max(0)+V.min(0))/2
def norm(V,face='+y',ref=None):
    """Nose to +x, up +y, feet on 0, a unit long; `face` says where the nose points in a file whose up is z."""
    V=np.asarray(V,float); x,y,z=V.T
    M={'+y':(y,z,x),'-y':(-y,z,-x),'+x':(x,z,-y),'-x':(-x,z,y)}[face]
    V=np.stack(M,1); return V
def unit(V,ref=None):
    r=V if ref is None else ref; lo,hi=r.min(0),r.max(0); L=hi[0]-lo[0]; return (V-np.array([lo[0],lo[1],(lo[2]+hi[2])/2]))/L
def look(V,T,out,views=('side','front','top'),s=1000,box=None,J=None,sub=0.05):
    """Straight views with a grid of the unit."""
    P=[]
    for k,(a,b,c,sg) in {'side':(0,1,2,1),'front':(2,1,0,1),'top':(0,2,1,1)}.items():
        if k not in views: continue
        U=V[:,[a,b]]; lo=U.min(0)-0.03; hi=U.max(0)+0.03
        if box and k in box: lo,hi=np.array(box[k][:2]),np.array(box[k][2:])
        z=s/max(hi-lo); w,h=((hi-lo)*z).astype(int); I=np.full((h,w,3),235,np.uint8)
        X=V[T]; N=np.cross(X[:,1]-X[:,0],X[:,2]-X[:,0]); A=np.linalg.norm(N,axis=1)+1e-20; r=np.random.default_rng(0); n=2500000; i=r.choice(len(T),n,p=A/A.sum()); p,q=r.random(n),r.random(n); m=p+q>1; p[m]=1-p[m]; q[m]=1-q[m]
        Y=X[i,0]+p[:,None]*(X[i,1]-X[i,0])+q[:,None]*(X[i,2]-X[i,0]); M=(N/A[:,None])[i]
        u=((Y[:,a]-lo[0])*z).astype(int); v=(h-(Y[:,b]-lo[1])*z).astype(int); ok=(u>=0)&(u<w)&(v>=0)&(v<h); o=np.argsort(Y[:,c]*sg); o=o[ok[o]]
        L=np.clip(M@(np.eye(3)[c]*0.65+np.eye(3)[b]*0.6+np.eye(3)[a]*0.3),0,1)*0.75+0.25; I[v[o],u[o]]=(L[:,None]*220)[o]
        im=Image.fromarray(I); D=ImageDraw.Draw(im)
        for t in np.arange(np.ceil(lo[0]/sub)*sub,hi[0],sub): D.line([((t-lo[0])*z,0),((t-lo[0])*z,h)],fill=(255,90,90) if abs(t*10-round(t*10))<1e-6 else (120,120,200)); D.text(((t-lo[0])*z+1,1),f'{t:.2f}',fill=(0,0,0))
        for t in np.arange(np.ceil(lo[1]/sub)*sub,hi[1],sub): D.line([(0,h-(t-lo[1])*z),(w,h-(t-lo[1])*z)],fill=(255,90,90) if abs(t*10-round(t*10))<1e-6 else (120,120,200)); D.text((1,h-(t-lo[1])*z),f'{t:.2f}',fill=(0,0,0))
        for j in J or []:
            p0,p1=np.array(j[2]),np.array(j[3]); D.line([((p0[a]-lo[0])*z,h-(p0[b]-lo[1])*z),((p1[a]-lo[0])*z,h-(p1[b]-lo[1])*z)],fill=(0,160,0),width=3); D.text(((p0[a]-lo[0])*z+4,h-(p0[b]-lo[1])*z),j[0],fill=(0,90,0))
        P.append(im)
    W=max(p.width for p in P); S=Image.new('RGB',(W,sum(p.height for p in P)+8*len(P)),'white'); y=0
    for p in P: S.paste(p,(0,y)); y+=p.height+8
    S.save(out)
def paw(f,x,z,w,l,h,y=0,turn=0,n=4,k=0.004,heel=0.5):
    """Toes of a foot whose middle is at x,z: w wide, l long, h high."""
    a=np.radians(turn); d=np.array([np.cos(a),0,np.sin(a)]); s=np.array([-np.sin(a),0,np.cos(a)]); c=np.array([x,y,z])
    r=w/n*0.62; body=f.ball(c-d*l*heel*0.35+[0,h*0.5,0],(l*0.45,h*0.62,w*0.42)); f.add(body,h*0.35)
    for i in range(n):
        t=(i-(n-1)/2)/((n-1)/2) if n>1 else 0; far=l*(0.5-0.13*t*t)
        A=c+s*t*(w/2-r)*0.86-d*l*0.1+[0,h*0.62,0]; B=c+s*t*(w/2-r)*1.04+d*(far-r*1.1)+[0,r*0.92,0]; M=c+s*t*(w/2-r)+d*(far-l*0.27)+[0,h*0.52,0]
        f.add(f.tube([A,M,B],[r*0.95,r*1.02,r*0.9]),k)
    return f
def bake(V,W,J,turns,long={},thin={}):
    """Bends the rest: turns are degrees (nose up, to the right) of joints."""
    names=[j[0] for j in J]; M={}; G={}; E={j[0]:np.array(j[3]) for j in J}
    def off(n,p):
        # a stretched bone carries what hangs on it
        K=np.eye(4)
        if p in G: a=np.r_[np.array([j[2] for j in J if j[0]==n][0]),1.]; K[:3,3]=(G[p]@a-a)[:3]
        return K
    for n,p,a,b in J:
        up=M[p] if p else np.eye(4); q=np.eye(4); t=turns.get(n)
        if t is not None:
            t=np.radians(np.broadcast_to(t,1) if np.ndim(t)==0 else t); t=np.r_[t,np.zeros(3-len(t))]; c,s=np.cos,np.sin
            Rz=np.array([[c(t[0]),-s(t[0]),0],[s(t[0]),c(t[0]),0],[0,0,1]]); Ry=np.array([[c(t[1]),0,-s(t[1])],[0,1,0],[s(t[1]),0,c(t[1])]]); Rx=np.array([[1,0,0],[0,c(t[2]),-s(t[2])],[0,s(t[2]),c(t[2])]])
            R=Ry@Rz@Rx; a=np.array(a); q[:3,:3]=R; q[:3,3]=a-R@a
        if n in long or n in thin:
            d=np.array(b)-np.array(a); d=d/np.linalg.norm(d); S=np.eye(3)*thin.get(n,1.0); S+=np.outer(d,d)*(long.get(n,1.0)-thin.get(n,1.0)); K=np.eye(4); K[:3,:3]=S; K[:3,3]=np.array(a)-S@np.array(a)
            G[n]=K
        M[n]=up@off(n,p)@q
    A=np.stack([M[n]@G.get(n,np.eye(4)) for n in names]); H=np.c_[V,np.ones(len(V))]; X=np.einsum('jab,vb->vja',A,H)[:,:,:3]; X=np.einsum('vja,vj->va',X,W)
    J2=[(n,p,(M[n]@np.r_[a,1])[:3].tolist(),(M[n]@G.get(n,np.eye(4))@np.r_[b,1])[:3].tolist()) for n,p,a,b in J]; return X,J2
def rebase(V,J,eye,others=()):
    lo,hi=V.min(0),V.max(0); L=hi[0]-lo[0]; o=np.array([lo[0],lo[1],0]); g=lambda p:((np.array(p)-o)/L)
    return g(V),[(n,p,g(a).tolist(),g(b).tolist()) for n,p,a,b in J],(g(eye[:3]).tolist()+[eye[3]/L] if eye else None),[g(x) for x in others]
def pairs(J):
    """Right joints get their left twins."""
    out=[]
    for n,p,a,b in J:
        out.append((n,p,list(map(float,a)),list(map(float,b))))
    for n,p,a,b in J:
        if n.endswith('_r'): out.append((n[:-1]+'l',p[:-1]+'l' if p.endswith('_r') else p,[a[0],a[1],-a[2]],[b[0],b[1],-b[2]]))
    # parents first
    names=[]; res=[]
    while len(res)<len(out):
        for j in out:
            if j[0] not in names and (j[1] is None or j[1] in names): names.append(j[0]); res.append(j)
    return res
def weights(V,F,J,h=0.008,power=6,even=12,far=None,only=None):
    """By the way through the body to each bone."""
    m=trimesh.Trimesh(V,F,process=False); f=Field(V.min(0)-3*h,V.max(0)+3*h,h); ins=f.inside(V,F)
    q=np.clip(np.round((V-f.lo)/h).astype(int),0,f.n-1); ins[tuple(q.T)]=1
    X=V[F]; 
    for w in ((1,0,0),(.5,.5,0),(0,.5,.5),(.5,0,.5),(1/3,1/3,1/3)): p=np.round((np.tensordot(np.array(w),X,(0,1))-f.lo)/h).astype(int); ins[tuple(np.clip(p,0,f.n-1).T)]=1
    ids=-np.ones(f.n,int); ids[ins]=np.arange(ins.sum()); n=ins.sum(); R=[];C=[];D=[]
    for d in [(a,b,c) for a in (-1,0,1) for b in (-1,0,1) for c in (-1,0,1) if (a,b,c)>(0,0,0)]:
        s0=tuple(slice(max(0,-k),f.n[i]-max(0,k)) for i,k in enumerate(d)); s1=tuple(slice(max(0,k),f.n[i]-max(0,-k)) for i,k in enumerate(d))
        a,b=ids[s0].ravel(),ids[s1].ravel(); k=(a>=0)&(b>=0); R.append(a[k]);C.append(b[k]);D.append(np.full(k.sum(),h*np.linalg.norm(d)))
    G=sparse.csr_matrix((np.concatenate(D),(np.concatenate(R),np.concatenate(C))),(n,n)); G=G+G.T
    P=f.lo+np.argwhere(ins)*h; K=cKDTree(P); W=np.zeros((len(V),len(J)))
    for k,(nm,p,a,b) in enumerate(J):
        a,b=np.array(a),np.array(b); L=np.linalg.norm(b-a); S=a+(b-a)*np.linspace(0.06,0.94,max(3,int(L/h*2)))[:,None]; src=np.unique(K.query(S)[1])
        W[:,k]=dijkstra(G,directed=False,indices=src,min_only=True)[ids[tuple(q.T)]]
    W[~np.isfinite(W)]=9; W=np.maximum(W,h*0.5); w=(W.min(1,keepdims=True)/W)**power
    if only: only(V,w,[j[0] for j in J])
    A=m.edges_unique; n=len(V); B=sparse.coo_matrix((np.ones(len(A)*2),(np.r_[A[:,0],A[:,1]],np.r_[A[:,1],A[:,0]])),(n,n)).tocsr(); B=sparse.diags(1/np.maximum(np.asarray(B.sum(1)).ravel(),1))@B
    w/=w.sum(1,keepdims=True)
    for _ in range(even): w=0.5*w+0.5*(B@w)
    return w/w.sum(1,keepdims=True)
def save(name,J,eye,parts):
    for p in parts: assert closed(p[1],p[2]),(name,p[0],'is open')
    np.save(f'/home/user/t-creatures/rigs/rig_{name}.npy',np.array(dict(name=name,joints=J,eye=eye,parts=parts),object)); print(name,[(p[0],len(p[2])) for p in parts])
