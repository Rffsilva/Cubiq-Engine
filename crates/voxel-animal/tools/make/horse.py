from lib import *; import os,shutil
if not os.path.exists('w/horse0.npy'): shutil.copy('rigs/rig_horse.npy','w/horse0.npy')
o=np.load('w/horse0.npy',allow_pickle=True).item(); _,V,F,W=o['parts'][0]; J=o['joints']
V,J=bake(V,W,J,{'neck':24,'head':-14},{'neck':1.30},{'neck':.96,'head':.94})
j={n:(np.array(a),np.array(b)) for n,p,a,b in J}; e0=np.array(o['eye'][:3]); 
f=Field(V.min(0)-.03,V.max(0)+.03,.0036); f.add(f.of(V,F)); x,y,z=f.grid(); O=np.ones(f.n,np.float32)
# muscles kept, their edges rounded; the head and the ears stay sharp
d=np.clip(f.d,-.03,.03); soft=ndimage.gaussian_filter(d,2.4); h=j['head'][0]; keep=np.clip(((x-h[0])*.8+(y-h[1])*.35)/.05,0,1); keep=np.maximum(keep,np.clip((.30-y)/.10,0,1)*.55); f.d=(soft*(1-keep)+ndimage.gaussian_filter(d,.8)*keep).astype(np.float32)
# hooves: cones that widen to the ground, on slim pasterns
def box(x0,x1,y0,y1): return (np.maximum.reduce([x0-x+0*y+0*z,x-x1+0*y+0*z,y0-y+0*x+0*z,y-y1+0*x+0*z])*O).astype(np.float32)
f.cut(box(.13,.32,-1,.070),.02); f.cut(box(.44,.60,-1,.070),.02)
for s in (1,-1):
    for X,Z,t in ((.183,.0745,.018),(.512,.0995,.014)):
        f.add(f.tube([(X-.006,.105,s*Z),(X+t*.3,.070,s*Z),(X+t*1.2,.042,s*Z)],[.0235,.0225,.0225]),.02)
        g=f.tube([(X+t*1.25,.046,s*Z),(X+t*2.0,-.010,s*Z)],[.0245,.0355]); f.add(np.maximum(g,(y-.0405)*O),.0015)
f.cut(y*O)
V,F=f.mesh(12500,even=4); lo=V[:,1].min()
J=[(n,p,a,b) for n,p,a,b in J]; 
for i,(n,p,a,b) in enumerate(J):
    s=1 if n.endswith('_r') else -1
    if n[:3]=='toe': J[i]=(n,p,[.186,.075,s*.0745],[.235,.012,s*.0745])
    if n[:3]=='foo': J[i]=(n,p,a,[.186,.075,s*.0745])
    if n[:3]=='fin': J[i]=(n,p,[.514,.075,s*.0995],[.555,.012,s*.0995])
    if n[:3]=='han': J[i]=(n,p,a,[.514,.075,s*.0995])
Ws=weights(V,F,J,h=.007)
# the crest, from the brow to the withers
T=cKDTree(V); m=np.abs(V[:,2])<.012; nk=V[m]
from scipy.interpolate import PchipInterpolator as Pc
def top(px):
    k=nk[np.abs(nk[:,0]-px)<.012]; return k[:,1].max()
h0=j['head'][0]; wx=.585; bx=h0[0]+.040; mx=h0[0]+.008
xs=np.linspace(wx,bx,15); ys=np.array([top(a) for a in xs]); ys=ndimage.gaussian_filter1d(ys,1,mode='nearest'); print(np.round(np.c_[xs,ys],3).tolist())
C=Pc(xs,ys); r=np.random.default_rng(5)
g=Field((xs[0]-.12,ys[0]-.28,-.13),(bx+.12,ys.max()+.05,.13),.0031)
def side_z(px,py):
    k=V[(np.abs(V[:,0]-px)<.016)&(np.abs(V[:,1]-py)<.016)]; return max(k[:,2].max(),0) if len(k) else 0.0
N=26
for i in range(N):   # locks fall to the right, each over the one before it
    t=i/(N-1); px=wx+.012+(mx-.012-wx)*t; py=float(C(px)); L=(.10+.075*np.sin(np.pi*min(1,t*1.05)))*(1+.16*(r.random()-.5)); P=[]; back=-.030-.02*(1-t)
    for u in np.linspace(0,1,8):
        q=(px+back*u*1.1+.006*np.sin(u*5+i),py+.010*(1-u)*(u<.99)-L*max(0,u-.08)); zz=side_z(*q) if u>.12 else 0
        P.append((q[0],q[1],(zz+.006+.003*np.sin(i*2.4)) if u>.12 else .004))
    P=np.array(P); P[:,2]=ndimage.gaussian_filter1d(P[:,2],.8,mode='nearest'); R=[.0125,.0135,.0135,.0128,.0115,.0095,.0065,.0025]
    g.add(g.tube(P,R),.0035)
g.add(g.tube([(a,C(a)+.001,0) for a in np.linspace(wx,bx,12)],[.006]+[.0115]*10+[.009]),.006)
g.add(g.tube([(mx,C(mx),0),(bx,C(bx)+.002,0)],[.012,.011]),.004)
for i,(dz,dl) in enumerate(((-.014,.07),(.0,.088),(.013,.075))): # forelock
    a=np.array([bx,C(bx)+.002,dz*.6]); P=[a+[u*.050,-u*dl*(.35+.65*u),dz*u] for u in np.linspace(0,1,6)]; g.add(g.tube(P,[.0095,.0095,.009,.0075,.005,.002]),.004)
mv,mf=g.mesh(5000,even=2); wm=Ws[T.query(mv)[1]]; nm=[q[0] for q in J]
for k,n in enumerate(nm):
    if n[:3] in('ear','arm','leg'): wm[:,k]=0
wm/=wm.sum(1,keepdims=True)
# the tail: a dock, then strands that swell and run out
a=np.array([.028,.548,0]); g=Field((-.14,.02,-.075),(.09,.60,.075),.0033)
line=Pc(np.linspace(0,1,7),np.array([[.045,.556,0],[.012,.553,0],[-.020,.505,0],[-.034,.41,0],[-.038,.30,0],[-.032,.19,0],[-.018,.085,0]]))
g.add(g.tube(line(np.linspace(0,.35,8)),[.021,.022,.0225,.024,.026,.027,.026,.022]),.005)
for i in range(34):
    ph=i*2.399; q=np.sqrt((i+.5)/34); end=.80+.2*(1-q*.8)*r.random()+.0; u=np.linspace(.08,end,11); s=(u-.08)/(end-.08); w=.036*np.sin(np.pi*np.clip(s*.9+.06,0,1))**.75+.004
    P=line(u)+np.stack([np.cos(ph)*q*w*1.15,0*u,np.sin(ph)*q*w*.8],1)+np.stack([.004*np.sin(s*7+i),0*s,.004*np.sin(s*6+i*1.7)],1); g.add(g.tube(P,.0085*np.sin(np.pi*np.clip(s*.93+.07,0,1))**.55+.0012),.003)
tv,tf=g.mesh(5000,even=2)
ix={n:nm.index(n) for n in nm}; tj=line([.10,.42,.68,.97]).tolist()
for i,(n,p,a,b) in enumerate(J):
    if n=='tail': J[i]=(n,p,tj[0],tj[1])
    if n=='tail2': J[i]=(n,p,tj[1],tj[2])
    if n=='tail3': J[i]=(n,p,tj[2],tj[3])
tw=np.zeros((len(tv),len(J))); at=[(ix['tail'],.50),(ix['tail2'],.36),(ix['tail3'],.18)]
for (k0,a0),(k1,a1) in zip(at,at[1:]):
    t=np.clip((a0-tv[:,1])/(a0-a1),0,1); q=(tv[:,1]<=a0)&(tv[:,1]>a1); tw[q,k0]=1-t[q]; tw[q,k1]=t[q]
tw[tv[:,1]>.50,ix['tail']]=1; tw[tv[:,1]<=.18,ix['tail3']]=1
for n in('tail','tail2','tail3'): Ws[:,ix['hips']]+=Ws[:,ix[n]]; Ws[:,ix[n]]=0
E0=j['head'][0]; 
# the eye went with the head
o0=np.load('w/horse0.npy',allow_pickle=True).item(); ev,_=bake(np.array([e0]),np.eye(len(o0['joints']))[[nm.index('head')]],o0['joints'],{'neck':24,'head':-14},{'neck':1.30},{'neck':.96,'head':.94}); eye=[*ev[0],o['eye'][3]*.94]
allv=np.concatenate([V,mv,tv]); lo=allv.min(0); L=allv[:,0].max()-lo[0]; c=np.array([lo[0],V[:,1].min(),0]); G=lambda p:((np.array(p)-c)/L)
J=[(n,p,G(a).tolist(),G(b).tolist()) for n,p,a,b in J]; eye=G(eye[:3]).tolist()+[eye[3]/L]; V,mv,tv=G(V),G(mv),G(tv); print('eye',np.round(eye,4))
X=np.concatenate([V,mv,tv]); Y=np.concatenate([F,mf+len(V),tf+len(V)+len(mv)]); look(X,Y,'w/a.png',J=J,s=1300,views=('side','front'))
save('horse',J,eye,[('skin',V,F,Ws),('mane',mv,mf,wm),('tail',tv,tf,tw)])
