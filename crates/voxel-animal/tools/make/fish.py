"""Fish and whales, our own: a body lofted from its true side and top outline, fins of rays."""
from lib import *
from scipy.interpolate import PchipInterpolator as Pc
def body(prof,ex=2.15,n=130,m=72):
    s,t,b,w=np.array(prof,float).T; u=(np.linspace(0,1,n)**1.25)*(s[-1]-0)+0; T,B,Wd=[Pc(s,k)(u) for k in (t,b,w)]
    a=np.arange(m)/m*2*np.pi; c,q=np.cos(a),np.sin(a); f=lambda v:np.sign(v)*np.abs(v)**(2/ex)
    V=[];F=[]
    for i in range(n):
        y=np.where(q>0,f(q)*T[i],f(q)*-B[i]); mid=0
        # widest a little under the middle
        V.append(np.stack([np.full(m,1-u[i]),y+mid,f(c)*Wd[i]],1))
    V=np.concatenate(V)
    for i in range(n-1):
        for j in range(m): a0=i*m+j;b0=i*m+(j+1)%m; F+=[(a0,b0,b0+m),(a0,b0+m,a0+m)]
    k=len(V); V=np.r_[V,[[1-u[0],(T[0]+B[0])/2,0],[1-u[-1],(T[-1]+B[-1])/2,0]]]
    for j in range(m): F+=[(k,(j+1)%m,j),(k+1,(n-1)*m+j,(n-1)*m+(j+1)%m)]
    F=np.array(F); 
    if trimesh.Trimesh(V,F,process=False).volume<0: F=F[:,::-1]
    return V,F,(Pc(s,t),Pc(s,b),Pc(s,w))
def fin(base,tip,rays,thick=(.0042,.0011),bow=0.0,notch=.012,steps=9,split=True,side=(0,0,1),ray=.0016,curl=0.0):
    """base, tip: points along the root and along the edge. Gives the skin between and the rays on it."""
    base,tip=np.array(base,float),np.array(tip,float); tb,tt=[np.r_[0,np.cumsum(np.linalg.norm(np.diff(p,axis=0),axis=1))] for p in (base,tip)]
    e=np.linspace(0,1,rays); Bp=Pc(tb/tb[-1],base)(e); Tp=Pc(tt/tt[-1],tip)(e); side=np.array(side,float); side/=np.linalg.norm(side)
    k=2; E=np.linspace(0,1,(rays-1)*k+1); g=np.linspace(0,1,steps); V=[];F=[]
    B2=Pc(e,Bp)(E); T2=Pc(e,Tp)(E); n=len(E); M=np.zeros((n,steps,3)); th=np.zeros((n,steps))
    for i in range(n):
        on=i%k==0; r=1 if on else 1-notch*2.5
        for j,t in enumerate(g): M[i,j]=B2[i]+(T2[i]-B2[i])*t*r; M[i,j]+=side*(np.sin(np.pi*E[i])*bow*t+curl*t*t); th[i,j]=(thick[0]*(1-t)+thick[1]*t)*(1.0 if on else .72)
    X=np.concatenate([(M+th[:,:,None]*side).reshape(-1,3),(M-th[:,:,None]*side).reshape(-1,3)]); o=n*steps
    q=lambda i,j,s:i*steps+j+s*o
    for i in range(n-1):
        for j in range(steps-1): F+=[(q(i,j,0),q(i+1,j,0),q(i+1,j+1,0)),(q(i,j,0),q(i+1,j+1,0),q(i,j+1,0)),(q(i,j,1),q(i+1,j+1,1),q(i+1,j,1)),(q(i,j,1),q(i,j+1,1),q(i+1,j+1,1))]
    ring=[q(i,0,0) for i in range(n)]+[q(n-1,j,0) for j in range(1,steps)]+[q(i,steps-1,0) for i in range(n-2,-1,-1)]+[q(0,j,0) for j in range(steps-2,0,-1)]
    for a,b in zip(ring,ring[1:]+ring[:1]): F+=[(a,a+o,b+o),(a,b+o,b)]
    F=np.array(F)
    if trimesh.Trimesh(X,F,process=False).volume<0: F=F[:,::-1]
    # the rays, forked near the edge
    RV=[];RF=[]
    def rod(P,r0,r1,h):
        P=np.array(P); d=np.gradient(P,axis=0); d/=np.linalg.norm(d,axis=1,keepdims=True)+1e-12; s=np.cross(d,side); s/=np.linalg.norm(s,axis=1,keepdims=True)+1e-12; k0=len(RV)
        for i,p in enumerate(P):
            r=r0+(r1-r0)*i/(len(P)-1); hh=h[i]
            RV.extend([p+s[i]*r,p+side*(hh+r*.6),p-s[i]*r,p-side*(hh+r*.6)])
        f=[]
        for i in range(len(P)-1):
            for j in range(4): a=k0+i*4+j;b=k0+i*4+(j+1)%4; f+=[(a,b,b+4),(a,b+4,a+4)]
        l=k0+(len(P)-1)*4; f+=[(k0,k0+2,k0+1),(k0,k0+3,k0+2),(l,l+1,l+2),(l,l+2,l+3)]
        f=np.array(f); 
        if trimesh.Trimesh(np.array(RV),f,process=False).volume<0: f=f[:,::-1]
        RF.append(f)
    for i in range(0,n,k):
        L=np.linalg.norm(M[i,-1]-M[i,0]); 
        if L<.012: continue
        J=list(range(steps)); P=M[i]; h=th[i]*.95
        if split and 0<i<n-1:
            c=steps//2; rod(P[:c+1],ray,ray*.8,h[:c+1])
            for sg in (-1,1):
                m0=M[i+sg]; w=np.linspace(0,.55,steps-c)[:,None]; rod(P[c:]*(1-w)+m0[c:]*w,ray*.75,ray*.35,h[c:]*.95)
        else: rod(P,ray*(1.5 if i==0 else 1),ray*.5,h)
    return (X,F),(np.array(RV),np.concatenate(RF))
def axis_w(X,J,line):
    """Weights along x for the joints of a line, tail to head."""
    names=[j[0] for j in J]; W=np.zeros((len(X),len(J))); at=[(n,(J[names.index(n)][2][0]+J[names.index(n)][3][0])/2) for n in line]; at.sort(key=lambda a:a[1]); x=X[:,0]
    for (n0,a),(n1,b) in zip(at[:-1],at[1:]):
        t=np.clip((x-a)/(b-a),0,1); t=t*t*(3-2*t); m=(x>=a)&(x<=b); W[m,names.index(n0)]=1-t[m]; W[m,names.index(n1)]=t[m]
    W[x<at[0][1],names.index(at[0][0])]=1; W[x>at[-1][1],names.index(at[-1][0])]=1; return W
def join(L):
    V=[];F=[];k=0
    for v,f in L: V.append(v);F.append(f+k);k+=len(v)
    return np.concatenate(V),np.concatenate(F)
def flip(m): V,F=m; return V*[1,1,-1],F[:,::-1]

def hair(P,R,m=8):
    """A closed round thread through points."""
    P=np.array(P,float); e=np.linspace(0,1,len(P)); g=np.linspace(0,1,14); P=Pc(e,P)(g); R=Pc(e,np.array(R,float))(g); V=[];F=[]
    d=np.gradient(P,axis=0); d/=np.linalg.norm(d,axis=1,keepdims=True); u=np.cross(d,[.3,.2,1.]); u/=np.linalg.norm(u,axis=1,keepdims=True); w=np.cross(d,u); a=np.arange(m)/m*2*np.pi
    for i in range(len(P)): V.append(P[i]+R[i]*(np.cos(a)[:,None]*u[i]+np.sin(a)[:,None]*w[i]))
    V=np.concatenate(V+[P[:1],P[-1:]]); n=len(P)
    for i in range(n-1):
        for j in range(m): a0=i*m+j;b0=i*m+(j+1)%m; F+=[(a0,b0,b0+m),(a0,b0+m,a0+m)]
    for j in range(m): F+=[(n*m,(j+1)%m,j),(n*m+1,(n-1)*m+j,(n-1)*m+(j+1)%m)]
    F=np.array(F)
    if trimesh.Trimesh(V,F,process=False).volume<0: F=F[:,::-1]
    return V,F
