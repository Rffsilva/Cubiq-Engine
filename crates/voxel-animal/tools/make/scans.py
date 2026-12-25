"""Scanned animals made ready: the frog, the crab and the owl."""
from loft import *
from scan import scan
def frog():
    V,F=scan('2d002f73',90); V=unit(V); C=split(V,F); C=sorted(C,key=lambda c:-len(c[1])); V,F=C[0]; h=.0036
    f=Field(V.min(0)-.02,V.max(0)+.02,h); f.add(f.of(V,F)); 
    for s in (1,-1): f.add(f.ball((.868,.326,s*.094),(.030,.034,.024)))
    J=pairs([('hips',None,(.12,.16,0),(.32,.17,0)),('spine','hips',(.32,.17,0),(.50,.18,0)),('chest','spine',(.50,.18,0),(.68,.20,0)),('head','chest',(.70,.20,0),(1.,.24,0)),('haunch_r','hips',(.24,.12,.17),(.05,.08,.20)),('shin_r','haunch_r',(.05,.07,.18),(.24,.03,.44)),('arm_r','chest',(.62,.12,.22),(.58,.09,.31)),('hand_r','arm_r',(.60,.07,.31),(.78,.02,.31))])
    finish('frog',f,J,(.868,.326,.094,.037),faces=11000,even=1)
def mirror(f):
    """The z>0 half on both sides; the grid must be even about z=0."""
    d=f.d; f.d=np.concatenate([d[:,:,:d.shape[2]//2:-1],d[:,:,d.shape[2]//2:]],2) if d.shape[2]%2 else d; return f
def even(lo,hi,h):
    n=int(np.ceil(max(abs(lo[2]),abs(hi[2]))/h)); return (lo[0],lo[1],-n*h),(hi[0],hi[1],n*h)
def crab():
    V,F=scan('36fcdd98',90); V=unit(V); C=split(V,F); C=sorted(C,key=lambda c:-len(c[1])); V,F=C[0]; h=.0042; k=.02
    f=Field(*even(V.min(0)-k,V.max(0)+k,h),h); f.add(f.of(V,F)); mirror(f)
    for s in (1,-1): f.add(f.tube([(.655,.285,s*.085),(.70,.312,s*.092),(.715,.332,s*.094)],[.013,.012,.013]),.008); f.add(f.ball((.715,.335,s*.094),(.018,.019,.017)),.002)
    J=pairs([('hips',None,(.25,.2,0),(.35,.2,0)),('spine','hips',(.35,.2,0),(.48,.2,0)),('chest','spine',(.48,.2,0),(.60,.22,0)),('head','chest',(.60,.24,0),(.72,.28,0)),
      ('claw_r','chest',(.60,.24,.36),(.76,.24,.40)),('claw2_r','claw_r',(.78,.24,.38),(1.,.26,.10)),
      ('walker_r','hips',(.27,.22,.13),(.15,.18,.35)),('walker2_r','hips',(.33,.2,.33),(.17,.17,.60)),('walker3_r','spine',(.40,.2,.40),(.48,.18,.62)),('walker4_r','spine',(.46,.2,.42),(.64,.12,.57))])
    finish('crab',f,J,(.715,.336,.094,.0205),faces=12000,even=1)
def owl():
    V,F=scan('0e65de59',32); lo,hi=V.min(0),V.max(0)
    V0,_=scan('0e65de59',-58); a=V0.min(0); L=V0[:,0].max()-a[0]; c0=(V0[:,2].max()+V0[:,2].min())/2
    V=np.stack([(V0[:,2]-c0)/L,(V0[:,1]-a[1])/L,.41-(V0[:,0]-a[0])/L],1); T=trimesh.Trimesh(V,F,process=False)
    if T.volume<0: F=F[:,::-1]
    h=.0055; f=Field(*even((-.47,.42,-.24),(.42,1.23,.24),h),h); f.add(f.of(V,F)); x,y,z=f.grid(); O=np.ones(f.n,np.float32)
    # off with the branch and the old feet, which lie before the tail and under the belly
    d=np.maximum((y-.675-np.clip(x-.1,0,1)*.25),-(x+.10))*-1; f.d=np.maximum(f.d,(np.minimum(.690+np.clip(x-.1,0,1)*.2-y,x+.10)*O)); mirror(f)
    f.d=ndimage.gaussian_filter(f.d,.6)
    f.cut(f.ball((-.155,.605,0),(.06,.05,.2)),.01); f.cut(f.tube([(-.215,.565,-.2),(-.215,.565,.2)],.018),.005); f.cut(f.tube([(-.245,.515,-.2),(-.245,.515,.2)],.032),.005)
    # its head looks to one side: a face of our own, a heart with two dishes
    f.add(f.ball((.255,1.065,0),(.118,.140,.150)),.03)
    for s in (1,-1):
        f.cut(f.ball((.405,1.075,s*.060),(.062,.078,.064)),.012)
        R=[(.352,1.165,s*.012),(.340,1.178,s*.055),(.312,1.150,s*.108),(.295,1.08,s*.132),(.308,1.0,s*.105),(.338,.955,s*.045),(.348,.945,0)]; f.add(f.tube(Pc(np.linspace(0,1,7),np.array(R))(np.linspace(0,1,30)),.011),.012)
    f.add(f.tube([(.350,1.165,0),(.366,1.10,0),(.372,1.055,0)],[.014,.015,.013]),.02); f.add(f.tube([(.370,1.06,0),(.392,1.03,0),(.388,1.0,0)],[.015,.0125,.004]),.004)
    for s in (1,-1):
        f.add(f.ball((.03,.70,s*.075),(.095,.10,.062)),.05); f.add(f.tube([(.045,.66,s*.075),(.055,.60,s*.078),(.058,.545,s*.08)],[.05,.034,.024]),.03)
        for t in (-24,4,34): q=np.radians(t*s); f.add(f.tube([(.055,.535,s*.08),(.055+.07*np.cos(q),.535,s*.08+.07*np.sin(q)),(.055+.115*np.cos(q),.522,s*.08+.115*np.sin(q))],[.020,.015,.012]),.012); f.add(f.tube([(.055+.115*np.cos(q),.526,s*.08+.115*np.sin(q)),(.055+.143*np.cos(q),.518,s*.08+.143*np.sin(q))],[.010,.004]),.004)
        f.add(f.tube([(.055,.533,s*.08),(-.01,.522,s*.085),(-.035,.515,s*.087)],[.020,.013,.006]),.01)
    J=pairs([('hips',None,(-.05,.76,0),(.05,.82,0)),('spine','hips',(.05,.82,0),(.12,.90,0)),('chest','spine',(.12,.90,0),(.18,.98,0)),('neck','chest',(.18,.98,0),(.21,1.03,0)),('head','neck',(.21,1.03,0),(.38,1.05,0)),('tail','hips',(-.12,.73,0),(-.27,.64,0)),('tail2','tail',(-.27,.64,0),(-.45,.52,0)),
      ('leg_r','hips',(.02,.74,.07),(.04,.68,.075)),('knee_r','leg_r',(.04,.68,.075),(.05,.61,.078)),('foot_r','knee_r',(.05,.61,.078),(.055,.545,.08)),('toe_r','foot_r',(.055,.545,.08),(.17,.52,.08))])
    finish('owl',f,J,(.333,1.078,.062,.027),faces=12000,even=1)
if __name__=='__main__': globals()[sys.argv[1]]()
