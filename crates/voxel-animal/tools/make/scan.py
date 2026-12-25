from lib import *
def scan(id,face,yaw=0,pitch=0,roll=0,n=60000):
    m=trimesh.load(f'obj/{id}.glb',force='mesh',process=False); V,F=np.array(m.vertices,float),np.array(m.faces)
    V,F=weld(V,F,1e-6); 
    if len(F)>n*4: V,F=fast_simplification.simplify(V.astype(np.float32),F,target_count=n*3,agg=5); V=np.array(V,float); F=np.array(F)
    y=np.radians(face); R=np.array([[np.cos(y),0,np.sin(y)],[0,1,0],[-np.sin(y),0,np.cos(y)]]); p,r=np.radians(pitch),np.radians(roll)
    R=np.array([[np.cos(p),-np.sin(p),0],[np.sin(p),np.cos(p),0],[0,0,1]])@np.array([[1,0,0],[0,np.cos(r),-np.sin(r)],[0,np.sin(r),np.cos(r)]])@R
    return V@R.T,F
if __name__=='__main__':
    V,F=scan(sys.argv[1],float(sys.argv[2])); C=split(V,F); C=sorted(C,key=lambda c:-len(c[1])); print(len(C),[len(c[1]) for c in C[:6]],V.min(0),V.max(0)); V=unit(V); look(V,F,'w/a.png',s=int(sys.argv[3]) if len(sys.argv)>3 else 1100)
