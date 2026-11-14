/** A construction kit for tests: figures authored as ordinary segments, connector edges, fills, a rotation basis and
 * vertices placed on it (ids from 1). It is the kit the rig examples were written with in JavaScript; the examples
 * themselves are built by the engine now (styk_edit::rig_examples), so this copy only makes test figures.
 * Every visible edge is a connector. A zero-position connector transfers yaw to its children; Smart Stretch
 * compresses their world-space depth axis. Vertical offsets stay world-aligned. */
const TAU=Math.PI*2;
const C={ink:[40,66,85],blue:[30,143,202],cyan:[55,185,205],orange:[235,143,55],violet:[138,107,202],pale:[153,181,194]};
export function construction(){
  const segments=[],polyfills=[];
  const add=(parent,length,angle,name,{width=0,color=C.ink,rig,control=false,opacity=1}={})=>{
    const id=segments.length+1;
    segments.push({segment_id:id,parent_id:parent,length,angle_rad:angle,thickness:width,bend_rad:0,
      primitive_code:0,aux_code:control?0:1,flags:control?0:256,segment_type:'line',segment_kind:'line',
      color_rgb:color.slice(),transparency:Math.round((1-opacity)*255),visible:width>0,z_order:id,name,...(rig?{_stykRig:rig}:{})});
    return id;
  };
  const edge=(a,b,{color=C.ink,width=2,name='Edge',position=.5,control=false,opacity=1}={})=>
    add(a,position,0,name,{color,width,control,opacity,rig:{connector:{start:a,end:b,restLength:100}}});
  const face=(ids,color,opacity=.1)=>polyfills.push({segment_ids:ids,color_rgb:color.slice(),color_alpha:opacity,z_order:-1});
  const basis=({yaw=-.35,tilt=.42,axis=Math.PI/2,prefix=''}={})=>{
    const turn=add(0,165,yaw,`${prefix}Turn · drag to rotate`,{control:true});
    const depth=add(0,tilt*100,axis,`${prefix}Depth · Ctrl-drag`,{control:true,rig:{stretch:{restLength:100,min:0,max:1,width:'keep'}}});
    const frame=edge(0,turn,{width:0,position:0,name:`${prefix}Rotation frame`});
    return {turn,depth,frame};
  };
  const vertex=(b,r,angle,height=0,name='Vertex')=>{
    const radial=add(b.frame,r,angle,`${name} · projected radius`,{rig:{follow:{driver:b.depth,mode:'stretch',influence:1}}});
    return height?add(radial,Math.abs(height),height<0?-Math.PI/2:Math.PI/2,name,{rig:{orientation:'world'}}):radial;
  };
  const ring=(b,r,height,n=16,phase=0)=>Array.from({length:n},(_,i)=>vertex(b,r,phase+i*TAU/n,height));
  const loop=(ids,style)=>ids.forEach((id,i)=>edge(id,ids[(i+1)%ids.length],style));
  return {segments,polyfills,add,edge,face,basis,vertex,ring,loop};
}
