from fish import *
def carp(name,prof,tail,dorsal,anal,pelvic,pect,gill,mouth,eye,extra=None,faces=9000,ex=2.15,rays=(22,20,9,8,12),h=.0031):
    V,F,(T,B,Wd)=body(prof,ex); f=Field((V[:,0].min()-.02,V[:,1].min()-.02,V[:,2].min()-.02),(1.03,V[:,1].max()+.02,V[:,2].max()+.02),h); f.add(f.of(V,F)); x,y,z=f.grid(); O=np.ones(f.n,np.float32)
    # gill cover: a plate that stands a little off the side, with a groove behind it
    g=np.array(gill); P=Pc(np.linspace(0,1,len(g)),g)(np.linspace(0,1,24))
    def on(px,py):  # half width of the body there
        s=1-px; t=T(s) if py>0 else -B(s); return float(Wd(s)*max(1-abs(py/t)**ex,0)**(1/ex))
    for s in (1,-1):
        Q=[(a,b,s*(on(a,b)+.0005)) for a,b in P]; f.cut(f.tube(Q,.0052),.002)
        Q=[(a+.0085,b*.97,s*(on(a+.0085,b*.97)-.0035)) for a,b in P]; f.add(f.tube(Q,.0068),.006)
        a,b,r=eye[0],eye[1],eye[3]; f.cut(f.ball((a,b,s*(on(a,b)+r*.2)),(r*1.15,r*1.1,r*.75)),.003); f.add(f.ball((a-.002,b+r*.95,s*(on(a,b+r)-.003)),(r*1.4,r*.45,r*.5)),.006)
        f.cut(f.ball((a+(1-a)*.45,b+.012,s*(on(a+(1-a)*.45,b+.012)+.0005)),(.004,.003,.003)),.002)
    mouth(f,on)
    V,F=f.mesh(faces,even=3); parts=[('skin',V,F)]
    fins,rs=[],[]
    def put(b,t,n,**k): a,r=fin(b,t,n,**k); return a,r
    def arc(xs,top=True,sink=.006): return [(a,float((T if top else B)(1-a))+(-sink if top else sink),0) for a in xs]
    mids=[put(tail[0],tail[1],rays[0],thick=(.006,.0012),notch=.004),put(arc(dorsal[0]),dorsal[1],rays[1]),put(arc(anal[0],False),anal[1],rays[2])]
    M=join([m[0] for m in mids]); R=join([m[1] for m in mids])
    def pair(spec,n):
        b,t,side=spec; a,r=fin(b,t,n,side=side,bow=.004); return a,r
    pel=pair(pelvic,rays[3]); pec=pair(pect,rays[4])
    c=float(-V[:,1].min()); 
    J=[('hips',None,(.36,0,0),(.5,0,0)),('spine','hips',(.5,0,0),(.65,0,0)),('chest','spine',(.65,0,0),(.765,0,0)),('head','chest',(.765,0,0),(1.,0,0)),('tail','hips',(.36,0,0),(.27,0,0)),('tail2','tail',(.27,0,0),(.175,0,0)),('tail3','tail2',(.175,0,0),(0.01,0,0)),('fin_r','chest',tuple(np.mean(pect[0],0)),tuple(np.mean(pect[1],0)))]
    J=pairs(J); nm=[j[0] for j in J]; line=['tail3','tail2','tail','hips','spine','chest','head']
    A=lambda X:axis_w(X,J,line)
    FV,FF=join([M,pel[0],flip(pel[0])]); RV,RF=join([R,pel[1],flip(pel[1])]); wf,wr=A(FV),A(RV)
    out=[('skin',V,F,A(V))]
    def pw(X,k):
        w=np.zeros((len(X),len(J))); d=np.linalg.norm(X-np.mean(pect[0],0)*[1,1,1 if k=='fin_r' else -1],axis=1); w[:,nm.index(k)]=1; return w
    m=[(FV,FF,wf)]; r=[(RV,RF,wr)]
    for k,g in (('fin_r',lambda q:q),('fin_l',flip)):
        a,b=g(pec[0]); m.append((a,b,pw(a,k))); a,b=g(pec[1]); r.append((a,b,pw(a,k)))
    for nme,L in (('fin',m),('ray',r)): X,Y=join([l[:2] for l in L]); out.append((nme,X,Y,np.concatenate([l[2] for l in L])))
    if extra: out+=extra(on,A)
    lo=min(p[1][:,1].min() for p in out); x0=min(p[1][:,0].min() for p in out); L=1-x0; g=lambda p:(np.array(p)-[x0,lo,0])/L
    ez=on(eye[0],eye[1]); e=g((eye[0],eye[1],ez-eye[3]*.45)).tolist()+[eye[3]/L]
    J=[(n,p,g(a).tolist(),g(b).tolist()) for n,p,a,b in J]; out=[(n,g(v),t,w) for n,v,t,w in out]
    X,Y=join([(p[1],p[2]) for p in out]); look(X,Y,'w/a.png',J=None,s=1300); print('eye',np.round(e,4)); save(name,J,e,out); return out
if __name__=='__main__':
    prof=[(0,.012,-.012,.010),(.012,.026,-.024,.021),(.05,.049,-.043,.040),(.12,.082,-.066,.060),(.2,.112,-.090,.074),(.3,.134,-.108,.079),(.4,.136,-.116,.076),(.5,.122,-.110,.065),(.6,.098,-.091,.049),(.7,.069,-.064,.032),(.77,.052,-.049,.022),(.82,.047,-.045,.015),(.86,.048,-.046,.008)]
    def mouth(f,on):
        # thick lips that point a little down, two feelers a side
        f.add(f.tube([(.978,-.004,.022),(.992,-.0045,.012),(.998,-.005,0),(.992,-.0045,-.012),(.978,-.004,-.022)],.0085),.006); f.add(f.tube([(.972,-.024,.019),(.984,-.024,.010),(.988,-.024,0),(.984,-.024,-.010),(.972,-.024,-.019)],.0075),.006)
        f.cut(f.tube([(.960,-.0145,.034),(.985,-.0145,.017),(.999,-.0145,0),(.985,-.0145,-.017),(.960,-.0145,-.034)],.0028),.001)
    def feel(on,A):
        L=[hair(q,r) for q,r in (([(.966,-.014,.026),(.960,-.024,.040),(.950,-.040,.045),(.936,-.052,.044)],[.0044,.0036,.0026,.0012]),([(.978,.000,.020),(.979,-.004,.031),(.973,-.014,.036),(.965,-.022,.036)],[.0034,.0028,.0021,.0011]))]
        V,F=join(L+[flip(m) for m in L]); return [('feeler',V,F,A(V))]
    tail=([(.20,.043,0),(.165,.046,0),(.150,.022,0),(.147,0,0),(.150,-.022,0),(.165,-.044,0),(.20,-.043,0)],[(.075,.120,0),(.022,.142,0),(.002,.128,0),(.012,.078,0),(.058,.0,0),(.012,-.078,0),(0.,-.122,0),(.020,-.136,0),(.075,-.114,0)])
    dorsal=(np.linspace(.615,.30,9),[(.585,.200,0),(.562,.212,0),(.530,.196,0),(.485,.176,0),(.42,.156,0),(.35,.134,0),(.275,.112,0),(.252,.088,0)])
    anal=(np.linspace(.315,.245,5),[(.275,-.130,0),(.250,-.138,0),(.225,-.118,0),(.205,-.080,0)])
    pelvic=([(.545,-.106,.030),(.530,-.107,.028),(.512,-.104,.024)],[(.500,-.150,.066),(.462,-.158,.066),(.438,-.140,.052),(.440,-.118,.034)],(.15,-.55,.82))
    pect=([(.752,-.060,.056),(.750,-.073,.052),(.744,-.085,.046)],[(.685,-.062,.118),(.640,-.072,.122),(.622,-.088,.112),(.640,-.104,.092),(.685,-.104,.066)],(.35,.75,.55))
    gill=[(.800,.066),(.782,.045),(.768,.012),(.772,-.025),(.792,-.055),(.835,-.066),(.880,-.056)]
    carp('carp',prof,tail,dorsal,anal,pelvic,pect,gill,mouth,(.915,.018,0,.0125),feel)
