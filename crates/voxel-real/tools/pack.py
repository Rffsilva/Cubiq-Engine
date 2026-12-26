#!/usr/bin/env python3
"""Turns free models (glTF) into small ones for voxel-real: few faces, one small picture for each
material, all in one file.

  python3 -I pack.py one MODEL.gltf OUT.real [faces] [dots]   one model
  python3 -I pack.py less IN.real OUT.real faces dots         a packed one, smaller
  python3 -I pack.py all LIST.tsv DIR real.bin                every model of the list, joined

LIST.tsv has a line for each: name, metres of its longest side (0 = as in the file), turn about the
up axis in degrees, kind, words, author, address. DIR holds NAME.real of each.
Needs numpy, pillow, trimesh and meshoptimizer."""
import sys,io,json,zlib,struct,ctypes
import numpy as np
from PIL import Image
Image.MAX_IMAGE_PIXELS=None

def varint(v):
    out=bytearray()
    for x in v:
        x=int(x)
        while x>127: out.append(x&127|128); x>>=7
        out.append(x)
    return bytes(out)
def steps(a):
    a=a.astype(np.int64); d=np.diff(a,axis=0,prepend=np.zeros((1,a.shape[1]),np.int64)); d=((d+32768)%65536)-32768
    z=np.where(d>=0,2*d,-2*d-1).astype(np.uint32)
    return (z&255).astype(np.uint8).T.tobytes()+(z>>8).astype(np.uint8).T.tobytes()

def groups(path):
    """Points, faces, places in the picture and the picture, one for each material."""
    import trimesh
    s=trimesh.load(path,process=False,force='scene'); by={}; plain=[]
    for node in s.graph.nodes_geometry:
        T,g=s.graph[node]; m=s.geometry[g]
        if not isinstance(m,trimesh.Trimesh) or len(m.faces)==0: continue
        v=trimesh.transform_points(m.vertices,T); f=np.asarray(m.faces)
        if np.linalg.det(T[:3,:3])<0: f=f[:,::-1]
        mat=getattr(m.visual,'material',None); uv=getattr(m.visual,'uv',None)
        if mat is None and m.visual.kind=='vertex': raise ValueError('colours on its corners')
        if mat is not None and str(getattr(mat,'alphaMode',None) or 'OPAQUE')=='BLEND': 
            fac=getattr(mat,'baseColorFactor',None)
            by.setdefault('see-through',0); by['see-through']+=1
        if mat is not None and getattr(mat,'alphaMode',None)=='MASK': by['mask']=by.get('mask',0)+1
        img=getattr(mat,'baseColorTexture',None) if mat is not None else None
        fac=np.asarray(getattr(mat,'baseColorFactor',None) if getattr(mat,'baseColorFactor',None) is not None else [255,255,255,255],float)
        if fac.max()<=1.0 and fac.dtype==float and not (fac==255).any(): fac=fac*255
        ro=getattr(mat,'roughnessFactor',None); me=getattr(mat,'metallicFactor',None); mr=getattr(mat,'metallicRoughnessTexture',None)
        ro=1.0 if ro is None else ro; me=1.0 if me is None else me
        if mat is None: ro,me=0.8,0.0
        if img is None or uv is None or len(uv)!=len(v): plain.append((v,f,fac,ro,me)); continue
        k=(id(img),tuple(fac),ro,me); e=by.setdefault(k,dict(v=[],f=[],uv=[],n=0,img=img,fac=fac,mr=mr,ro=ro,me=me,occ=getattr(mat,'occlusionTexture',None)))
        e['v'].append(v); e['f'].append(f+e['n']); e['uv'].append(np.stack([uv[:,0],1-uv[:,1]],1)); e['n']+=len(v)
    out=[]
    flags={k:by.pop(k) for k in('see-through','mask') if k in by}
    for e in by.values():
        d=np.asarray(e['img'].convert('RGB'),np.float32); d=d*(e['fac'][:3]/255)
        if e['mr'] is not None:
            arm=np.asarray(e['mr'].convert('RGB').resize((d.shape[1],d.shape[0])),np.float32)/255
            ro,me=arm[...,1]*e['ro'],arm[...,2]*e['me']
            if e['occ'] is not None: d=d*(0.35+0.65*arm[...,:1])
        else: ro=np.full(d.shape[:2],e['ro'],np.float32); me=np.full(d.shape[:2],e['me'],np.float32)
        uv=np.concatenate(e['uv']); H,W=d.shape[:2]; lo,hi=uv.min(0),uv.max(0)
        if lo.min()>=0 and hi.max()<=1:   # only the part of the picture that is used
            x0,y0=np.maximum(np.floor(lo*[W,H]).astype(int)-2,0); x1,y1=np.minimum(np.ceil(hi*[W,H]).astype(int)+2,[W,H])
            d,ro,me=(q[y0:y1,x0:x1] for q in(d,ro,me)); uv=(uv*[W,H]-[x0,y0])/[x1-x0,y1-y0]
        out.append((np.concatenate(e['v']),np.concatenate(e['f']),uv,d,ro,me))
    if plain:
        # All plain colours in one picture, four dots each.
        lin=lambda c:np.where(c<=.0031308,c*12.92,1.055*np.maximum(c,1e-9)**(1/2.4)-.055)
        n=len(plain); d=np.zeros((4,4*n,3),np.float32); ro=np.zeros((4,4*n),np.float32); me=ro.copy(); V=[];F=[];U=[];k=0
        for i,(v,f,fac,r,m) in enumerate(plain):
            d[:,4*i:4*i+4]=lin(fac[:3]/255)*255; ro[:,4*i:4*i+4]=r; me[:,4*i:4*i+4]=m
            V.append(v);F.append(f+k);U.append(np.tile([[(i+.5)/n,.5]],(len(v),1)));k+=len(v)
        out.append((np.concatenate(V),np.concatenate(F),np.concatenate(U),d,ro,me))
    return out,flags

def small(v,f,uv,want):
    import meshoptimizer as mo
    from meshoptimizer import simplifier
    P,Z,X=ctypes.POINTER,ctypes.c_size_t,ctypes.c_float; w=simplifier.lib.meshopt_simplifyWithAttributes; w.restype=Z   # the wheel leaves these out
    w.argtypes=[P(ctypes.c_uint),P(ctypes.c_uint),Z,P(X),Z,Z,P(X),Z,P(X),Z,P(ctypes.c_ubyte),Z,X,ctypes.c_uint,P(X)]
    key=np.concatenate([np.round((v-v.min(0))/max(np.ptp(v,0).max(),1e-9)*65535),np.round(uv*8192)],1)
    _,first,back=np.unique(key,axis=0,return_index=True,return_inverse=True); v,uv=v[first],uv[first]; f=back.reshape(-1)[f]
    f=f[(f[:,0]!=f[:,1])&(f[:,1]!=f[:,2])&(f[:,0]!=f[:,2])]
    if len(f)>want:
        p=((v-v.min(0))/max(np.ptp(v,0).max(),1e-9)).astype(np.float32); idx=f.astype(np.uint32).reshape(-1); out=np.zeros_like(idx)
        n=np.zeros((len(p),3),np.float32); fn=np.cross(p[f[:,1]]-p[f[:,0]],p[f[:,2]]-p[f[:,0]])
        for k in range(3): np.add.at(n,f[:,k],fn)
        n/=np.maximum(np.linalg.norm(n,axis=1,keepdims=True),1e-12)
        at=np.ascontiguousarray(np.concatenate([n,uv.astype(np.float32)],1).astype(np.float32))
        c=mo.simplify_with_attributes(out,idx,p,at,np.array([.35,.35,.35,.6,.6],np.float32),target_index_count=want*3,target_error=0.05,options=0)
        if c>want*3*1.5:   # full of seams and small pieces: less careful
            idx=out[:c].copy(); o2=np.zeros_like(idx); c=mo.simplify(o2,idx,p,target_index_count=want*3,target_error=0.1,options=mo.SIMPLIFY_PRUNE); out=o2
        f=out[:c].reshape(-1,3).astype(np.int64)
    idx=f.astype(np.uint32).reshape(-1); o=np.zeros_like(idx); mo.optimize_vertex_cache(o,idx,len(idx),len(v))
    # Points in the order in which the faces use them.
    seen,first,back=np.unique(o,return_index=True,return_inverse=True); order=np.argsort(first); rank=np.empty_like(order); rank[order]=np.arange(len(order))
    return v[seen[order]],rank[back.reshape(-1)].reshape(-1,3),uv[seen[order]]

def anew(v,f,uv,d,ro,me,want,dots):
    """For scans whose picture is in shreds: fewer faces first, then a new picture drawn on them."""
    import meshoptimizer as mo,xatlas
    from scipy.spatial import cKDTree
    size=np.ptp(v,0).max(); lo=v.min(0); k,back=np.unique(np.round((v-lo)/size*16383),axis=0,return_inverse=True); g=back.reshape(-1)[f]
    g=g[(g[:,0]!=g[:,1])&(g[:,1]!=g[:,2])&(g[:,0]!=g[:,2])]; p=(k/16383).astype(np.float32); i=g.astype(np.uint32).reshape(-1).copy(); o=np.zeros_like(i)
    c=mo.simplify(o,i,p,target_index_count=want*3,target_error=0.1,options=mo.SIMPLIFY_PRUNE)
    if c>want*3*1.5: i=o[:c].copy(); o=np.zeros_like(i); c=mo.simplify_sloppy(o,i,p,target_index_count=want*3,target_error=0.05)
    use,q=np.unique(o[:c],return_inverse=True); q=q.reshape(-1,3); p=p[use]
    # Colours: dots strewn over the old faces, the nearest one wins.
    t=(v-lo)/size; t=t[f]; area=np.linalg.norm(np.cross(t[:,1]-t[:,0],t[:,2]-t[:,0]),axis=1); r=np.random.default_rng(1); m=6*dots*dots
    pick=r.choice(len(f),m,p=area/area.sum()); w=r.random((m,2)); w[w.sum(1)>1]=1-w[w.sum(1)>1]; w=np.stack([1-w.sum(1),*w.T],1)[...,None]
    at=(t[pick]*w).sum(1); u=(uv[f[pick]]*w).sum(1)%1; H,W=d.shape[:2]; y,x=np.minimum((u[:,1]*H).astype(int),H-1),np.minimum((u[:,0]*W).astype(int),W-1)
    col=np.concatenate([d[y,x],ro[y,x,None]*255,me[y,x,None]*255],1); tree=cKDTree(at)
    a=xatlas.Atlas(); a.add_mesh(p,q.astype(np.uint32)); o=xatlas.PackOptions(); o.resolution=dots; o.padding=2; o.bilinear=True; a.generate(pack_options=o)
    vm,nf,nu=a[0]; W,H=a.width,a.height; P=p[vm]; where=np.zeros((H,W,3),np.float32); on=np.zeros((H,W),bool)
    for a3 in nf:
        c=nu[a3]*[W,H]-.5; l,h=np.floor(c.min(0)).astype(int),np.ceil(c.max(0)).astype(int)+1
        X,Y=np.meshgrid(np.arange(max(l[0],0),min(h[0],W)),np.arange(max(l[1],0),min(h[1],H))); e,g=c[1]-c[0],c[2]-c[0]; D=e[0]*g[1]-e[1]*g[0]
        if abs(D)<1e-12 or X.size==0: continue
        A=((X-c[0,0])*g[1]-(Y-c[0,1])*g[0])/D; B=(e[0]*(Y-c[0,1])-e[1]*(X-c[0,0]))/D; s=1.0/max(1,np.sqrt(abs(D))); s=min(s,.5)
        M=(A>-s)&(B>-s)&(A+B<1+s); new=M&~on[Y,X]|(M&(A>=0)&(B>=0)&(A+B<=1)); A,B=A[new],B[new]
        where[Y[new],X[new]]=P[a3[0]]+A[:,None]*(P[a3[1]]-P[a3[0]])+B[:,None]*(P[a3[2]]-P[a3[0]]); on[Y[new],X[new]]=True
    near=tree.query(where[on],k=4,workers=2)[1]; im=np.zeros((H,W,5),np.float32); im[on]=col[near].mean(1)
    # Beside the pieces the picture goes on, so that small sizes of it do not mix in black.
    from scipy.ndimage import distance_transform_edt
    y,x=distance_transform_edt(~on,return_distances=False,return_indices=True); im=im[y,x]
    return P*size+lo,nf.astype(np.int64),nu.astype(float),im[...,:3],im[...,3]/255,im[...,4]/255

def web(a,q):
    im=Image.fromarray(np.clip(np.round(a),0,255).astype(np.uint8)); b=io.BytesIO(); im.save(b,'WEBP',quality=q,method=6); c=io.BytesIO(); im.save(c,'WEBP',lossless=True,quality=80,method=4)
    return min(b.getvalue(),c.getvalue(),key=len) if len(c.getvalue())>1.3*len(b.getvalue()) else c.getvalue()   # flat colours stay as they are

def one(path,faces=7000,dots=512):
    G,flags=groups(path)
    if not G: raise ValueError('nothing in it')
    # glTF looks along z; Clay looks forward along x with right along z.
    return write([(np.stack([v[:,2],v[:,1],-v[:,0]],1),*r) for v,*r in G],flags,faces,dots)

def write(G,flags,faces,dots):
    area=lambda v,f:np.linalg.norm(np.cross(v[f[:,1]]-v[f[:,0]],v[f[:,2]]-v[f[:,0]]),axis=1).sum()/2+1e-12
    A=np.array([area(g[0],g[1]) for g in G]); A/=A.sum(); N=np.array([len(g[1]) for g in G],float); N/=N.sum()
    L=[]   # fewer faces first: thin ends may go, and the box is that of what stays
    for (v,f,uv,d,ro,me),a,n in zip(G,A,N):
        want=int(max(60,faces*(a+n)/2)); v0,f0,uv0=v,f,uv; v,f,uv=small(v,f,uv,want)
        if len(f)>1.4*want and want>400: v,f,uv,d,ro,me=anew(v0,f0,uv0,d,ro,me,want,max(64,int(dots*np.sqrt(a)*1.1))); v,f,uv=small(v,f,uv,10**9)
        if len(f): L.append((v,f,uv,d,ro,me,a))
    lo=np.min([g[0].min(0) for g in L],0); hi=np.max([g[0].max(0) for g in L],0); size=float((hi-lo).max())
    data=b''; head=[]
    for v,f,uv,d,ro,me,a in L:
        uv=uv-np.floor(uv.min(0)); ulo,uhi=uv.min(0),uv.max(0); us=np.maximum(uhi-ulo,1e-6)
        p=np.round((v-lo)/size*16383).astype(np.int64); u=np.round((uv-ulo)/us*4095).astype(np.int64)
        top=0; codes=[]
        for i in f.reshape(-1):
            codes.append(top-i); 
            if i==top: top+=1
        geo=zlib.compress(steps(p)+steps(u)+varint(codes),9)
        k=min(1.0,max(24,dots*np.sqrt(a)*1.1)/np.sqrt(d.shape[0]*d.shape[1])); wh=(max(4,round(d.shape[1]*k)),max(4,round(d.shape[0]*k)))
        im=np.asarray(Image.fromarray(np.clip(d,0,255).astype(np.uint8)).resize(wh,Image.LANCZOS))
        s=np.concatenate([ro,me],0); sw=(max(2,wh[0]//4),max(2,wh[1]//4)*2)
        flat=max(ro.std(),me.std())<0.03
        sh=b'' if flat else web(np.asarray(Image.fromarray(np.clip(s*255,0,255).astype(np.uint8)).resize(sw,Image.BOX)),60)
        pic=web(im,78); head.append(dict(points=len(v),faces=len(f),geo=len(geo),pic=len(pic),shine=len(sh),rough=round(float(ro.mean()),3),metal=round(float(me.mean()),3),uv=[*map(float,ulo),*map(float,us)]))
        data+=geo+pic+sh
    h=json.dumps(dict(size=size,box=[round(float(x),5) for x in (hi-lo)/size],groups=head),separators=(',',':')).encode()
    return struct.pack('<I',len(h))+h+data,flags,size,sum(x['faces'] for x in head),float((hi-lo)[1])

def unpack(path):
    """A packed model back as `groups` gives it."""
    b=open(path,'rb').read(); n=struct.unpack('<I',b[:4])[0]; h=json.loads(b[4:4+n]); at=4+n; out=[]
    for g in h['groups']:
        raw=zlib.decompress(b[at:at+g['geo']]); at+=g['geo']; n=g['points']
        def rows(raw,k):
            z=np.frombuffer(raw,np.uint8,2*k*n).reshape(2,k,n).astype(np.int64); z=z[0]|z[1]<<8
            return np.cumsum((z>>1)^-(z&1),1).T&65535
        p,u=rows(raw,3)/16383*h['size'],rows(raw[6*n:],2)/4095; f=[]; top=v=by=0
        for x in raw[10*n:]:
            v|=(x&127)<<by; by+=7
            if x<128: i=top-v; top=max(top,i+1); f.append(i); v=by=0
        d=np.asarray(Image.open(io.BytesIO(b[at:at+g['pic']])).convert('RGB'),np.float32); at+=g['pic']
        ro,me=np.full(d.shape[:2],g['rough'],np.float32),np.full(d.shape[:2],g['metal'],np.float32)
        if g['shine']:
            s=Image.open(io.BytesIO(b[at:at+g['shine']])).convert('L'); w,k=s.size; to=(d.shape[1],d.shape[0])
            ro,me=(np.asarray(s.crop((0,y,w,y+k//2)).resize(to),np.float32)/255 for y in(0,k//2))
        at+=g['shine']; out.append((p,np.array(f).reshape(-1,3),u*g['uv'][2:]+g['uv'][:2],d,ro,me))
    return out

if __name__=='__main__':
    if sys.argv[1]=='one':
        b,fl,size,n,_=one(sys.argv[2],*map(int,sys.argv[4:6])); open(sys.argv[3],'wb').write(b); print(len(b),fl,size,n)
    elif sys.argv[1]=='less':
        b,_,_,n,_=write(unpack(sys.argv[2]),{},*map(int,sys.argv[4:6])); open(sys.argv[3],'wb').write(b); print(len(b),n)
    else:
        L=[l.rstrip('\n').split('\t') for l in open(sys.argv[2]) if l.strip() and l[0]!='#']; names=[];body=b''
        for l in L:
            b=open(f'{sys.argv[3]}/{l[0]}.real','rb').read(); names.append([l[0],float(l[1]),float(l[2]),l[3],l[4],len(body),len(b)]); body+=b
        h=zlib.compress(json.dumps(names,separators=(',',':')).encode(),9); open(sys.argv[4],'wb').write(struct.pack('<I',len(h))+h+body); print(len(L),'models',len(body)>>20,'MB')
