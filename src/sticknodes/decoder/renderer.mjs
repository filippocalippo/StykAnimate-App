/** Independent geometry renderer, based on inspected format semantics.
 * SVG rasterization / filters are not the original application's GPU renderer.
 */
import {segmentCurve,toSegmentWorld,clamp,signedDegrees} from './geometry.mjs';
const finite=(v,d=0)=>Number.isFinite(v)?v:d;
/** Parent-first FK; static means an authored, non-draggable limb, NOT a world pin. */
export function layoutFigure(figure,{cachedXY=false}={}) {
 const poses=new Map(),globalScale=finite(figure.scale,1),root=figure.nodes[0],nodes=new Map(figure.nodes.map(n=>[n.id,n])),targets=new Map((figure.connections??[]).map(c=>[c.sourceId,c.targetId])),pending=new Set();
 // Connector anchors depend on two joints, which need not precede them in the
 // serialized tree. Resolve that dependency graph before placing descendants.
 const order=[],done=new Set();
 for(const first of figure.nodes){const stack=[{node:first,leave:false}];while(stack.length){const item=stack.pop(),node=item.node;if(item.leave){pending.delete(node.id);done.add(node.id);order.push(node);continue;}if(done.has(node.id))continue;if(pending.has(node.id))throw new Error(`Cyclic connector/parent dependency at node ${node.id}.`);pending.add(node.id);stack.push({node,leave:true});const deps=[node.parentId,...(node.connector&&targets.has(node.id)?[targets.get(node.id)]:[])];for(const id of deps){if(id==null)continue;const dependency=nodes.get(id);if(!dependency)throw new Error(`Missing joint ${id} required by node ${node.id}.`);if(!done.has(id))stack.push({node:dependency,leave:false});}}}
 for(const node of order){
  const parent=poses.get(node.parentId),start=parent?.end??{x:0,y:0};
  let local=finite(node.local_angle);if(node.kind==='root'&&!figure.posed&&(figure.build??0)<36)local=0;
  let angle=(parent?.angle??0)+local;
  if(node.is_angle_locked&&parent){const rootAngle=poses.get(root.id)?.angle??0,offset=finite(node.angle_lock_offset,finite(node.angle_lock_offset_minuend)-finite(node.angle_lock_offset_subtrahend));
   if(node.angle_lock_is_main_node)angle=rootAngle+offset;
   else{let anchor=nodes.get(node.parentId);while(anchor?.is_static&&anchor.parentId!=null)anchor=nodes.get(anchor.parentId);const anchorAngle=poses.get(anchor?.id)?.angle??0,relative=finite(node.angle_lock_relative_start,anchorAngle),rootStart=finite(node.angle_lock_stickfigure_start,rootAngle),multiplier=finite(node.angle_lock_relative_multiplier,1);angle=relative+signedDegrees(rootStart-rootAngle)*(multiplier-1)-signedDegrees(relative-anchorAngle)*multiplier+offset;}
  }
  const ns=node.use_segment_scale?finite(node.scale,1):1,L=finite(node.length)*ns*globalScale,rad=angle*Math.PI/180;
  let delta=cachedXY?{x:finite(node.local_x)*globalScale,y:-finite(node.local_y)*globalScale}:{x:Math.cos(rad)*L,y:-Math.sin(rad)*L};
  let connectorFraction=1;
  if(node.connector){const target=poses.get(targets.get(node.id));
   if(target){delta={x:target.end.x-start.x,y:target.end.y-start.y};const distance=Math.hypot(delta.x,delta.y),c=node.connector;connectorFraction=clamp(c.method===1?finite(c.percent,.5):distance?finite(c.value)*Math.abs(globalScale)/distance:0,0,1);if(c.reversed)connectorFraction=1-connectorFraction;}
   else if(Number.isFinite(node.connector.local_x)&&Number.isFinite(node.connector.local_y)){// Historical records without a connection table retain their saved offset from the full endpoint.
    const length=Math.hypot(delta.x,delta.y);connectorFraction=length?clamp(1-Math.hypot(node.connector.local_x,node.connector.local_y)*Math.abs(globalScale)/length,0,1):0;
   }
  }
  const drawEnd=node.kind==='root'?{x:0,y:0}:{x:start.x+delta.x,y:start.y+delta.y},end=node.connector?{x:start.x+delta.x*connectorFraction,y:start.y+delta.y*connectorFraction}:drawEnd;
  if(node.connector&&Math.hypot(delta.x,delta.y)>1e-9)angle=-Math.atan2(delta.y,delta.x)*180/Math.PI;
  if(L<0&&!node.connector)angle+=180;
  const scale=Math.abs(ns*globalScale),p={node,start,end,drawEnd,angle,length:Math.hypot(drawEnd.x-start.x,drawEnd.y-start.y),thickness:Math.abs(finite(node.thickness))*scale,scale,connectorFraction};
  const curved=['segment','rounded-segment','trapezoid'].includes(node.kind),sag=curved?finite(node.segment_curve_radius_and_default_curve_radius)*scale:0;
  p.curve=segmentCurve(p.length,sag,!!node.curve_circulization,Math.max(32,Math.abs(sag)>p.length?96:48));
  p.centerline=p.curve.points.map(q=>toSegmentWorld(p,q.x,q.y));poses.set(node.id,p);
 }
 return poses;
}
