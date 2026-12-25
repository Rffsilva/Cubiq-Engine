"""Keeps the middle of the breast and belly on the trunk, so that short or thin legs do not pull at it."""
import sys, numpy as np
for name in sys.argv[1:]:
    f=f'/home/user/t-creatures/rigs/rig_{name}.npy'; o=np.load(f,allow_pickle=True).item(); n=[j[0] for j in o['joints']]; J={j[0]:j for j in o['joints']}; out=[]
    for p in o['parts']:
        nm,V,T,W=p; W=np.array(W,float)
        if nm=='skin':
            for limb,trunk in (('arm','chest'),('elbow','chest'),('leg','hips'),('knee','hips')):
                for s in 'rl':
                    k=n.index(f'{limb}_{s}'); a=np.array(J[f'{limb}_{s}'][2]); z=abs(a[2]); t=np.clip((np.abs(V[:,2])/z-.25)/.4,0,1); t=t*t*(3-2*t)
                    # nor what lies far before or behind the bone
                    b=np.array(J[f'{limb}_{s}'][3]); lo,hi=min(a[0],b[0])-.09,max(a[0],b[0])+.09; q=np.clip(np.minimum(V[:,0]-lo,hi-V[:,0])/.05,0,1) if limb in('arm',) else 1
                    g=W[:,k]*(1-t*q); W[:,k]-=g; W[:,n.index(trunk)]+=g
        out.append((nm,V,T,W))
    o['parts']=out; np.save(f,np.array(o,object))
