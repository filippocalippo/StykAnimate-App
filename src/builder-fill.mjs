/** Build's fill on the canvas: the engine finds the closed shape under a point and the fill a click picks
 * (engine-build.mjs, styk_edit::fill); this module draws a shape's highlight over the stage. */
export {bucketRegion, enclosedRegions, pickFigureFill} from './engine/engine-build.mjs';
export function drawFillHighlight(ctx,points,project,{preview=false}={}) {
  if(!points?.length)return;
  ctx.save();ctx.beginPath();points.forEach((point,i)=>{const p=project(point);if(i)ctx.lineTo(p.x,p.y);else ctx.moveTo(p.x,p.y);});ctx.closePath();
  ctx.fillStyle=preview?'rgba(13,153,255,.2)':'rgba(13,153,255,.1)';ctx.fill();
  ctx.strokeStyle='#0d99ff';ctx.lineWidth=2;ctx.setLineDash(preview?[5,4]:[]);ctx.stroke();ctx.restore();
}
