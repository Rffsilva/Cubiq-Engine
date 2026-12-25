from lib import *
import os
if not os.path.exists('w/hound0.npy'): import shutil; shutil.copy('rigs/rig_hound.npy','w/hound0.npy')
o=np.load('w/hound0.npy',allow_pickle=True).item(); V,F=o['parts'][0][1:3]
f=Field((-.19,-.03,-.14),(1.04,.75,.14),0.0033)
f.add(f.of(V,F)); x,y,z=f.grid(); O=np.ones(f.n,np.float32)
def box(x0,x1,y0,y1,z0=-9,z1=9): return (np.maximum.reduce([x0-x+0*y+0*z,x-x1+0*y+0*z,y0-y+0*x+0*z,y-y1+0*x+0*z,z0-z+0*x+0*y,z-z1+0*x+0*y])*O).astype(np.float32)
# a long tail that tapers, in place of the stump
f.cut(box(-1,.135,.535,1),.03)
f.add(f.tube([(.15,.485,0),(.085,.505,0),(.02,.465,0),(-.045,.385,0),(-.095,.29,0),(-.125,.205,0)],[.035,.030,.0265,.022,.0165,.009]),.03)
# feet
f.cut(box(-1,.10,-1,.066),.03); f.cut(box(.60,.80,-1,.066),.03)
for s in (1,-1):
    f.add(f.tube([(.034,.115,s*.0735),(.028,.06,s*.0735),(.034,.036,s*.0735)],[.0195,.0215,.0235]),.03)
    f.add(f.tube([(.667,.125,s*.075),(.675,.06,s*.078),(.682,.036,s*.080)],[.0225,.0245,.026]),.03)
    paw(f,.052,s*.0745,.056,.098,.042); paw(f,.703,s*.081,.060,.102,.044)
f.cut((y-0)*O)
# the head: broad skull, a step before the eyes, a blunt deep muzzle
f.cut(box(.86,2,.40,.80),.03)
f.add(f.tube([(.80,.640,0),(.845,.645,0)],[.066,.058]),.03)
f.add(f.ball((.80,.672,0),(.062,.040,.060)),.03)
def pill(P,R,sz): # round in side view, wider or slimmer across
    zz=z/sz; out=np.full(f.n,9.,np.float32)
    for a,b,ra,rb in zip(P[:-1],P[1:],R[:-1],R[1:]):
        a,b=np.array(a),np.array(b); v=b-a; t=np.clip(((x-a[0])*v[0]+(y-a[1])*v[1])/(v@v),0,1); out=np.minimum(out,np.sqrt((x-a[0]-t*v[0])**2+(y-a[1]-t*v[1])**2+zz**2)-(ra+(rb-ra)*t))
    return (out*min(sz,1)).astype(np.float32)
f.add(pill([(.845,.630),(.915,.625),(.972,.624)],[.050,.0385,.033],.95),.022)
for s in (1,-1):
    f.add(f.tube([(.875,.606,s*.026),(.925,.600,s*.021),(.965,.603,s*.014)],[.019,.019,.016]),.012)      # lips
    f.add(f.ball((.838,.610,s*.045),(.036,.032,.020)),.02)                     # cheeks
    f.add(f.tube([(.835,.703,s*.028),(.868,.700,s*.026)],[.016,.013]),.018)      # brows
    f.cut(f.ball((.876,.680,s*.038),(.017,.011,.014)),.006)                    # sockets
f.add(f.ball((.996,.643,0),(.0135,.0135,.0175)),.004)
for s in (1,-1): f.cut(f.ball((1.007,.641,s*.0085),(.006,.004,.0035)),.003)
f.cut(f.tube([(1.012,.632,0),(1.008,.605,0)],[.0022,.0022]),.003)
f.add(pill([(.84,.594),(.90,.581),(.962,.588)],[.030,.0205,.0165],1.15),.012)
# the mouth is a slit up to the cheeks, so that the jaw can open
m=np.interp(x.ravel(),[.875,.90,.94,.98,1.02],[.592,.588,.592,.602,.612])[:,None,None]
f.cut(np.maximum(np.abs(y-m)-.0036,.878-x)*O)
# ears: flaps that hang free of the head
def flap(rows,thick):
    P=[];n=7
    for c,w,bulge in rows:
        for i in range(n):
            t=i/(n-1)*2-1; P.append((c[0]+w*t,c[1],c[2]+bulge*(1-t*t)))
    P=np.array(P); T=[]
    for r in range(len(rows)-1):
        for i in range(n-1): a=r*n+i; T+=[(a,a+1,a+n+1),(a,a+n+1,a+n)]
    A,B=trimesh.remesh.subdivide_loop(P,np.array(T),iterations=2); return A,B
for s in (1,-1):
    A,B=flap([((.785,.708,.050),.026,.004),((.790,.690,.066),.038,.008),((.798,.660,.079),.043,.010),((.806,.625,.088),.040,.010),((.814,.590,.091),.028,.007),((.820,.568,.090),.012,.003)],0); A[:,2]*=s
    f.add(f.of(A,B,thick=.0062,sheet=True),.007)
V,F=f.mesh(16000,even=3); V[:,1]-=V[:,1].min()
J=pairs([j for j in o['joints'] if not j[0].endswith('_l') and not j[0].startswith('tail') and not j[0].startswith('ear')]+[('jaw','head',(.862,.600,0),(.965,.590,0)),('tail','hips',(.105,.495,0),(.02,.465,0)),('tail2','tail',(.02,.465,0),(-.06,.365,0)),('tail3','tail2',(-.06,.365,0),(-.125,.21,0)),('ear_r','head',(.785,.70,.055),(.815,.585,.090))])
J=[(n,p,[a[0],a[1],a[2]],b) if n not in('toe_r','fingers_r') else (n,p,a,b) for n,p,a,b in J]
eye=[.876,.680,.0345,.0105]
look(V,F,'w/a.png',J=J,s=1100,views=('side','front'))
look(V,F,'w/b.png',s=700,views=('side','front','top'),box={'side':(.70,.52,1.02,.75),'front':(-.12,.52,.12,.75),'top':(.70,-.12,1.02,.12)})
W=weights(V,F,J,h=.006)
V,J=bake(V,W,J,{'jaw':4}); J=[j for j in J]
save('hound',J,eye,[('skin',V,F,W)])
