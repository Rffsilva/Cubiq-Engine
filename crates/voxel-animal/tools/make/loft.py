"""Shapes drawn along a path with flat or round sections, and plates laid on a loft."""
from fish import *
def loft(P,wide,thick,up,n=40,m=28,ex=2.0,ends=(1,1)):
    """Sections `wide` across the path and `thick` along `up`; its ends are rounded."""
    P=np.array(P,float); e=np.r_[0,np.cumsum(np.linalg.norm(np.diff(P,axis=0),axis=1))]; e/=e[-1]; g=(1-np.cos(np.linspace(0,np.pi,n)))/2
    k=lambda v:Pc(e,np.array(v,float))(g) if len(np.atleast_1d(v))==len(P) else np.repeat(np.array(v,float)[None],n,0)
    C,Wd,Tk=k(P),k(np.broadcast_to(wide,len(P))),k(np.broadcast_to(thick,len(P))); U=np.array(up,float); U=np.broadcast_to(U,(len(P),3)) if U.ndim==1 else U; U=Pc(e,np.array(U))(g)
    L=np.linalg.norm(np.diff(C,axis=0),axis=1).sum(); r=np.ones(n)
    for q,end in ((g,ends[0]),(1-g,ends[1])):
        if end:
            d=q*L/np.maximum(Wd[0 if q is g else -1]*end,1e-5); r*=np.sqrt(np.clip(1-(1-np.clip(d,0,1))**2,0,1))
    d=np.gradient(C,axis=0); d/=np.linalg.norm(d,axis=1,keepdims=True); S=np.cross(d,U); S/=np.linalg.norm(S,axis=1,keepdims=True); U=np.cross(S,d); a=np.arange(m)/m*2*np.pi; f=lambda v:np.sign(v)*np.abs(v)**(2/ex); r=np.maximum(r,.02)
    V=np.concatenate([C[i]+S[i]*(f(np.cos(a))*Wd[i]*r[i])[:,None]+U[i]*(f(np.sin(a))*Tk[i]*r[i])[:,None] for i in range(n)]+[C[:1],C[-1:]]); F=[]
    for i in range(n-1):
        for j in range(m): a0=i*m+j;b0=i*m+(j+1)%m; F+=[(a0,b0,b0+m),(a0,b0+m,a0+m)]
    for j in range(m): F+=[(n*m,(j+1)%m,j),(n*m+1,(n-1)*m+j,(n-1)*m+(j+1)%m)]
    F=np.array(F)
    if trimesh.Trimesh(V,F,process=False).volume<0: F=F[:,::-1]
    return V,F
def plate(outline,at,high=.006,sink=.003,rings=4,gap=.93,bulge=.35,fine=8):
    """A closed slab over an outline in the two numbers that `at` turns into a place and a way out."""
    O=np.array(outline,float); O=np.concatenate([np.linspace(O[i],O[(i+1)%len(O)],fine,endpoint=False) for i in range(len(O))]); c=O.mean(0); n=len(O); V=[];F=[]
    for side in (1,-1):
        k0=len(V); p,w=at(*c); V.append(p+w*(high*(1+bulge) if side>0 else -sink))
        for r in range(1,rings+1):
            t=r/rings*gap
            for o in O: p,w=at(*(c+(o-c)*t)); V.append(p+w*(high*(1+bulge*(1-t*t)) * (1 if r<rings else .75) if side>0 else -sink))
        f=[(k0,k0+1+j,k0+1+(j+1)%n) for j in range(n)]
        for r in range(rings-1):
            a=k0+1+r*n; b=a+n
            for j in range(n): q=(j+1)%n; f+=[(a+j,b+j,b+q),(a+j,b+q,a+q)]
        F+=[x if side>0 else x[::-1] for x in f]
    a=1+(rings-1)*n; b=a+1+rings*n
    for j in range(n): q=(j+1)%n; F+=[(a+j,b+j,b+q),(a+j,b+q,a+q)]
    V=np.array(V);F=np.array(F)
    if trimesh.Trimesh(V,F,process=False).volume<0: F=F[:,::-1]
    return V,F
def finish(name,f,J,eye,extra=(),faces=9000,even=3,w=None,s=1300,views=('side','front','top')):
    """Skin from the field and other meshes with weights by the joint they are on."""
    V,F=f.mesh(faces,even=even); W=(w or (lambda V,F:weights(V,F,J)))(V,F); out=[('skin',V,F,W)]; K=cKDTree(V)
    for nm,X,Y,*on in extra:
        if on: w1=np.zeros((len(X),len(J))); w1[:,[j[0] for j in J].index(on[0])]=1
        else: w1=W[K.query(X)[1]]
        out.append((nm,X,Y,w1))
    lo=min(p[1][:,1].min() for p in out); x0,x1=V[:,0].min(),V[:,0].max(); L=x1-x0; g=lambda p:(np.array(p)-[x0,lo,0])/L
    J=[(n,p,g(a).tolist(),g(b).tolist()) for n,p,a,b in J]; out=[(n,g(v),t,w) for n,v,t,w in out]; e=g(eye[:3]).tolist()+[eye[3]/L]
    X,Y=join([(p[1],p[2]) for p in out]); look(X,Y,'w/a.png',J=J,s=s,views=views); print('eye',np.round(e,4)); save(name,J,e,out); return out
