from lib import *
o=np.load(f'rigs/rig_{sys.argv[1]}.npy',allow_pickle=True).item(); V=np.concatenate([p[1] for p in o['parts']]); k=0; F=[]
for p in o['parts']: F.append(p[2]+k); k+=len(p[1])
look(V,np.concatenate(F),'w/a.png',s=int(sys.argv[2]) if len(sys.argv)>2 else 1200,J=o['joints'],views=sys.argv[3].split(',') if len(sys.argv)>3 else ('side','front','top'))
print(o['joints'],o['eye'])
