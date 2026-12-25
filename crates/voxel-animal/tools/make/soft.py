"""An octopus and a snake, our own."""
from loft import *
def octopus():
    h=.0045; f=Field((-.06,-.02,-.62),(1.06,.62,.62),h)
    # the bag leans back over the arms, eyes on bumps before it
    f.add(f.of(*loft([(.56,.12,0),(.50,.22,0),(.42,.32,0),(.31,.41,0),(.20,.455,0)],[.105,.088,.128,.150,.085],[.105,.095,.130,.150,.085],(1,.6,0),ends=(1,1))))
    f.add(f.ball((.53,.105,0),(.16,.075,.16)),.06)
    A=[20,62,108,155]; B=[]; suck=[]
    for i,a in enumerate(A):
        for s in (1,-1):
            q=np.radians(a); L=[.50,.56,.60,.54][i]; cu=[.9,-1.0,1.1,-1.1][i]*s; p=np.array([.53,.07,0.]); P=[p]; w=q*s; n=36
            for k in range(n):
                t=k/n; w+=cu*(.35*np.sin(t*5.0+i)+ (3.2*t**3))/n*3.0; p=p+np.array([np.cos(w),0,np.sin(w)])*L/n*1.12; y=.085*(1-min(t/.35,1))**2+.022*(1-t)+.012+ (.05*np.sin(np.pi*np.clip((t-.55)/.4,0,1)) if i%2==0 else 0); P.append(np.array([p[0],y,p[2]]))
            P=np.array(P); r=.050*(1-np.linspace(0,1,n+1)**.85*.86); f.add(f.tube(P[::1],r),.03); B.append((s,i,P)); 
            d=np.gradient(P,axis=0); d/=np.linalg.norm(d,axis=1,keepdims=True); S=np.cross(d,[0,1,0]); 
            for k in range(5,n-2):
                for sg in (1,-1):
                    c=P[k]+S[k]*sg*r[k]*.55+np.array([0,-r[k]*.80,0]); suck.append((c,r[k]*.34))
    f.d=f.d
    for c,r in suck:
        lo=np.maximum(((c-r*2-f.lo)/h).astype(int),0); hi=((c+r*2-f.lo)/h).astype(int)+2; g=tuple(slice(a,b) for a,b in zip(lo,hi)); X=np.sqrt((f.x[g[0]][:,None,None]-c[0])**2+(f.y[g[1]][None,:,None]-c[1])**2+(f.z[g[2]][None,None,:]-c[2])**2)-r; f.d[g]=smin(f.d[g],X,.004)
    for s in (1,-1): f.add(f.ball((.555,.215,s*.085),(.044,.044,.036)),.03); f.cut(f.ball((.575,.222,s*.128),(.026,.020,.022)),.006)
    f.add(f.tube([(.47,.18,.10),(.45,.16,.135)],[.026,.020]),.015); f.cut(f.tube([(.455,.165,.12),(.440,.152,.16)],.013),.003)
    J=[('hips',None,(.53,.07,0),(.53,.13,0)),('chest','hips',(.53,.13,0),(.50,.20,0)),('head','chest',(.50,.20,0),(.60,.21,0)),('mantle','chest',(.46,.26,0),(.24,.44,0))]
    for s,i,P in B:
        if s>0:
            n=['front','side','flank','rear'][i]; J+=[(f'{n}_r','hips',tuple(P[4]),tuple(P[18])),(f'{n}2_r',f'{n}_r',tuple(P[18]),tuple(P[34]))]
    J=pairs(J); finish('octopus',f,J,(.572,.218,.106,.021),faces=14000,even=2)
def snake():
    h=.0030; n=140; t=np.linspace(0,1,n); x=t*.97; z=.115*np.sin(t*np.pi*5.2+.5)*np.clip(t*4,.25,1)*np.clip((1.06-t)*4.5,0.0,1); r=.0215*np.clip(t/.38,.10,1)**.75*(1-.42*np.clip((t-.80)/.12,0,1)); y=r*.88
    lift=np.clip((t-.86)/.14,0,1); lift=.055*lift*lift*(3-2*lift); P=np.stack([x,y+lift,z],1)
    f=Field((-.03,-.005,-.17),(1.05,.11,.17),h); f.add(f.of(*loft(P,r,r*.90,(0,1,0),n=260,m=20)))
    H=P[-1]; f.add(f.of(*loft([H+[-.03,0,0],H+[-.005,.002,0],H+[.025,.002,0],H+[.052,-.002,0]],[.012,.0215,.0175,.009],[.010,.0145,.0125,.007],(0,1,0))),.008)
    for s in (1,-1): f.cut(f.tube([H+[.0,-.0035,s*.0215],H+[.025,-.003,s*.0175],H+[.050,-.005,s*.0075],H+[.057,-.005,0]],.0018),.0005); f.cut(f.ball(H+[.030,.0065,s*.0165],(.0055,.005,.004)),.001); f.add(f.ball(H+[.024,.0115,s*.0135],(.012,.004,.005)),.004)
    k=lambda a:tuple(P[int(a*(n-1))]); L=[.40,.50,.60,.70,.80,.90]
    J=[('hips',None,k(.42),k(.52)),('spine','hips',k(.52),k(.64)),('chest','spine',k(.64),k(.76)),('neck','chest',k(.76),k(.88)),('neck2','neck',k(.88),k(.985)),('head','neck2',(P[-3][0],P[-3][1],H[2]),tuple(H+[.055,0,0])),('tail','hips',k(.42),k(.30)),('tail2','tail',k(.30),k(.17)),('tail3','tail2',k(.17),k(0))]
    e=H+[.030,.0068,.0135]; finish('snake',f,J,(*e,.0048),faces=11000,even=2)
if __name__=='__main__':
    for n in sys.argv[1:]: globals()[n]()
