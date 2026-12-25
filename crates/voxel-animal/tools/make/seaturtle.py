from loft import *
# the shell, seen from the nose back: how far, top, bottom, half width
prof=[(.20,.004,-.004,.02),(.215,.030,-.028,.10),(.25,.066,-.046,.178),(.32,.108,-.062,.245),(.42,.138,-.070,.288),(.52,.142,-.070,.290),(.62,.126,-.064,.258),(.72,.096,-.053,.200),(.82,.058,-.038,.118),(.88,.030,-.022,.052),(.905,.008,-.008,.012)]
s,t,b,wd=np.array(prof).T; T,B,Wd=Pc(s,t),Pc(s,b),Pc(s,wd); s0,s1=.205,.90
def shell():
    n,m=48,64; u=np.linspace(0,1,n); u=s[0]+(s[-1]-s[0])*(1-np.cos(np.pi*u))/2; a=np.arange(m)/m*2*np.pi; V=[]
    for q in u: V.append(np.stack([np.full(m,1-q),np.where(np.sin(a)>0,np.sin(a)*T(q),-np.sin(a)*B(q)*np.abs(np.sin(a))**.0),np.cos(a)*Wd(q)],1))
    V=np.concatenate(V+[[[1-u[0],0,0],[1-u[-1],0,0]]]); F=[]
    for i in range(n-1):
        for j in range(m): x=i*m+j;y=i*m+(j+1)%m; F+=[(x,y,y+m),(x,y+m,x+m)]
    for j in range(m): F+=[(n*m,(j+1)%m,j),(n*m+1,(n-1)*m+j,(n-1)*m+(j+1)%m)]
    F=np.array(F); return V,(F[:,::-1] if trimesh.Trimesh(V,F,process=False).volume<0 else F)
def at(t,v):
    """t along from the front, v across: 1 the rim, over 1 the underside."""
    def P(t,v):
        q=s0+(s1-s0)*np.clip(t,.002,.998); a=np.arccos(np.clip(v,-1,1)); a=a if abs(v)<=1 else (-(abs(v)-1)*1.5 if v>0 else np.pi+(abs(v)-1)*1.5); y=np.sin(a); return np.array([1-q,y*T(q) if y>0 else -y*B(q),np.cos(a)*Wd(q)])
    e=.004; p=P(t,v); d=lambda x,y:P(t+x,v+y); g=np.cross(d(e,0)-d(-e,0),d(0,e)-d(0,-e)); g/=np.linalg.norm(g)+1e-12
    if g@(p-np.array([1-(s0+s1)/2,-.02,0]))<0: g=-g
    return p,g
A=[.075,.235,.42,.60,.78,.915]; M=[.155,.33,.51,.69,.85]; a,b=.22,.38; low=.80
P=[]
for i in range(5):
    w0,w1=(a if i else .26),(a if i<4 else .14); mi=M[i]; P.append(plate([(A[i],-w0),(mi,-b*(1 if i<4 else .8)),(A[i+1],-w1),(A[i+1],w1),(mi,b*(1 if i<4 else .8)),(A[i],w0)],at))
for sg in (1,-1):
    C=[.045]+M[1:4]+[.895]; C=[.05,.33,.51,.69,.90]
    for i in range(4):
        up=[(C[i],b if i else .30),(A[i+1],a),(C[i+1],b if i<3 else .26)] if i else [(A[0],.27),(M[0],b),(A[1],a),(M[1],b)]
        L=up+[(C[i+1]+.012,low),(C[i]+(.012 if i else .03),low if i else .74)]; P.append(plate([(x,sg*y) for x,y in L],at))
    E=np.linspace(.02,.985,12)
    for i in range(11): P.append(plate([(E[i],sg*.84),(E[i+1],sg*.84),(E[i+1],sg*1.09),(E[i],sg*1.09)],at,high=.005,rings=3,fine=5,gap=.95))
P.append(plate([(.012,-.5),(.055,-.32),(.055,.32),(.012,.5)],at,high=.005,rings=3))
Pl=join(P); S=shell(); Q=S[0].copy()
h=.0032; f=Field((-.06,-.16,-.62),(1.02,.18,.62),h)
mid=np.array([1-.52,0,0]); Q=(Q-mid)*[.95,.93,.93]+mid; f.add(f.of(Q,S[1])); S=(S[0]*[1,1,1],S[1]); S[0][:,1]=np.where(S[0][:,1]<0,S[0][:,1]*.45,S[0][:,1])
# head: a blunt wedge with a beak
neck=loft([(.72,-.010,0),(.80,.004,0),(.87,.022,0)],[.085,.064,.050],[.058,.050,.044],(0,1,0)); head=loft([(.835,.022,0),(.875,.030,0),(.92,.031,0),(.965,.022,0),(1.,.006,0)],[.044,.056,.050,.033,.014],[.038,.047,.045,.033,.018],(0,1,0),ex=2.2)
f.add(f.of(*neck),.02); f.add(f.of(*head),.02)
for sg in (1,-1):
    f.cut(f.tube([(.925,.002,sg*.052),(.965,.0005,sg*.034),(.992,-.004,sg*.012),(1.0,-.005,0)],.0026),.001)
    f.cut(f.ball((.938,.040,sg*.0485),(.017,.014,.010)),.003); f.add(f.tube([(.920,.050,sg*.046),(.938,.056,sg*.044),(.958,.050,sg*.036)],[.004,.006,.004]),.006)
    # fore flipper: a long blade swept back
    m=lambda L:[(x,y,sg*z) for x,y,z in L]
    f.add(f.of(*loft(m([(.70,-.018,.13),(.755,-.020,.235),(.745,-.024,.33),(.665,-.032,.43),(.56,-.044,.51),(.49,-.052,.545)]),[.050,.052,.058,.054,.036,.014],[.034,.026,.018,.012,.008,.005],(0,1,0),n=60)),.018)
    f.add(f.of(*loft(m([(.22,-.018,.09),(.155,-.024,.165),(.085,-.030,.215),(.035,-.034,.232)]),[.036,.044,.050,.024],[.024,.016,.010,.006],(0,1,0))),.014)
f.add(f.of(*loft([(.15,-.012,0),(.09,-.016,0),(.045,-.020,0)],[.026,.018,.006],[.018,.012,.005],(0,1,0))),.01)
J=pairs([('hips',None,(.30,0,0),(.42,0,0)),('spine','hips',(.42,0,0),(.58,0,0)),('chest','spine',(.58,0,0),(.74,0,0)),('neck','chest',(.78,0,0),(.86,.025,0)),('head','neck',(.86,.025,0),(1.,.012,0)),('tail','hips',(.13,-.013,0),(.05,-.02,0)),('flipper_r','chest',(.72,-.018,.17),(.745,-.024,.33)),('flipper2_r','flipper_r',(.745,-.024,.33),(.50,-.052,.54)),('paddle_r','hips',(.20,-.02,.11),(.045,-.034,.23))])
finish('seaturtle',f,J,(.938,.041,.0425,.0135),extra=[('shell',*S,'spine'),('plate',*Pl,'spine')],faces=9000)
