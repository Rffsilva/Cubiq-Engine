"""Keeps an ear's hold on the ear itself, so that larger ears do not carry the brow with them."""
import sys, numpy as np
for name in sys.argv[1:]:
    f=f'/home/user/t-creatures/rigs/rig_{name}.npy'; o=np.load(f,allow_pickle=True).item(); n=[j[0] for j in o['joints']]; J={j[0]:j for j in o['joints']}; out=[]
    for nm,V,T,W in o['parts']:
        W=np.array(W,float)
        for s in 'rl':
            k=n.index('ear_'+s); a,b=np.array(J['ear_'+s][2]),np.array(J['ear_'+s][3]); d=b-a; L=np.linalg.norm(d); d/=L; q=V-a; t=q@d/L; far=np.linalg.norm(q-np.outer(q@d,d),axis=1)/L
            m=np.clip((t+.05)/.3,0,1)*np.clip((.95-far)/.3,0,1); g=W[:,k]*(1-m); W[:,k]-=g; W[:,n.index('head')]+=g; print(name,s,L,(W[:,k]>.5).sum(),g.sum())
        out.append((nm,V,T,W))
    o['parts']=out; np.save(f,np.array(o,object))
