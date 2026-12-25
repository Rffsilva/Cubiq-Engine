from lib import *
C=np.load('w/d2.npy',allow_pickle=True); C=sorted(C,key=lambda c:-len(c[1]))
V,F=C[0]; V,F=weld(V,F); print(trimesh.Trimesh(V,F).is_watertight)
A,B=loop(V,F,1)
f=Field((-.03,-.03,-.13),(1.03,.62,.13),0.0031)
f.add(f.of(A,B))
f.add(f.of(*loop(*weld(*C[4]),1),thick=0.004,sheet=True),0.02)
f.add(f.of(*loop(*weld(*C[3]),1),thick=0.004,sheet=True),0.02)
# ears a little thicker, feet with toes in place of blocks
x,y,z=f.grid()
def drop(x0,x1,top):
    f.cut(np.maximum(y-top,np.maximum(x0-x,x-x1)).astype(np.float32)*np.ones(f.n,np.float32))
drop(.385,.60,.05); drop(.72,.86,.045)
for s in (1,-1):
    f.add(f.tube([(.392,.09,s*.052),(.418,.045,s*.053),(.43,.03,s*.053)],[.0165,.0175,.019]),.012); f.add(f.tube([(.755,.08,s*.052),(.766,.045,s*.053),(.785,.03,s*.053)],[.0185,.018,.019]),.012)
    paw(f,0.442,s*0.054,0.05,0.085,0.036); paw(f,0.80,s*0.054,0.053,0.088,0.038)
f.add(f.ball((.985,.438,0),(.018,.013,.0165)),.008)
f.cut((y-0.0)*np.ones(f.n,np.float32))
V,F=f.mesh(15000); V[:,1]-=V[:,1].min()
J=pairs([('hips',None,(.45,.36,0),(.56,.35,0)),('spine','hips',(.56,.35,0),(.68,.34,0)),('chest','spine',(.68,.34,0),(.82,.37,0)),('neck','chest',(.82,.37,0),(.885,.45,0)),('head','neck',(.885,.45,0),(1.,.44,0)),('jaw','head',(.915,.42,0),(.97,.40,0)),
('tail','hips',(.41,.34,0),(.28,.325,0)),('tail2','tail',(.28,.325,0),(.14,.33,0)),('tail3','tail2',(.14,.33,0),(0.01,.285,0)),
('leg_r','hips',(.44,.32,.048),(.475,.21,.048)),('knee_r','leg_r',(.475,.21,.048),(.37,.11,.05)),('foot_r','knee_r',(.37,.11,.05),(.42,.03,.053)),('toe_r','foot_r',(.42,.03,.053),(.475,.01,.053)),
('arm_r','chest',(.80,.31,.05),(.74,.215,.052)),('elbow_r','arm_r',(.74,.215,.052),(.755,.07,.052)),('hand_r','elbow_r',(.755,.07,.052),(.775,.028,.053)),('fingers_r','hand_r',(.775,.028,.053),(.83,.01,.053)),('ear_r','head',(.88,.50,.045),(.897,.575,.063))])
look(V,F,'w/a.png',J=J,s=1300,views=('side','front'))
W=weights(V,F,J)
eye=[.9275,.4745,.0445,.0108]
V,J=bake(V,W,J,{'tail':50,'tail2':-4,'tail3':-14}); V,J,eye,_=rebase(V,J,eye)
look(V,F,'w/a.png',J=J,s=1000,views=('side','front','top'))
print(eye); save('shepherd',J,eye,[('skin',V,F,W)])
