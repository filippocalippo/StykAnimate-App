/** Test sweeps translate normalized fixture parameters to ordinary joint edits.
 * These adapters are not shipped as app controls or saved with a figure.
 * The table is what the mechanisms' JavaScript builders returned beside their documents on main (6c05f59d): the
 * engine builds the examples now (styk_edit::rig_examples) and keeps neither the controls nor the proof joints. */
import {animationRotation} from '../../src/animation-origin.mjs';
const degree=Math.PI/180;
const control=(key,label,handle,channel,min,max,{scale=1,offset=0}={})=>({key,label,handle,channel,min,max,scale,offset});
/** The five mechanisms of the gallery, its order: their test controls and the joints their tests check. */
export const MECHANISM_EXAMPLES=Object.freeze([
  {id:'counter-rotating-gears',name:'Counter-rotating gears',controls:[control('drive','Drive',4,'angle',0,360,{scale:degree})],proof:{drive:4,reverse:7,left:2,right:3}},
  {id:'folding-fan',name:'Folding fan',controls:[control('open','Open',2,'angle',0,100,{scale:1.6*Math.PI/180,offset:-170*Math.PI/180})],proof:{drive:2,pivot:1,tips:[4,8,16,24,32,40,48,56,64]}},
  {id:'accordion-screen-3d',name:'Accordion screen',controls:[control('fold','Fold',3,'angle',0,80,{scale:degree}),control('depth','Depth',2,'length',5,100)],proof:{drive:3,depth:2,bottoms:[1,7,22,37,52],tops:[4,8,23,38,53],directions:[6,21,36,51]}},
  {id:'expanding-crate-3d',name:'Expanding crate',controls:[control('expand','Expand',2,'length',35,165)],proof:{drive:2,front:[4,5,6,7],back:[8,9,10,11]}},
  {id:'perspective-conveyor-3d',name:'Perspective conveyor',controls:[control('travel','Travel',3,'slide',0,95,{scale:.01}),control('direction','Direction',2,'angle',-55,20,{scale:degree})],proof:{travel:3,vanishing:2,cargo:[43,44,45,46],corners:[[-90,-100],[90,-100],[90,100],[-90,100]]}},
].map(example=>Object.freeze(example)));
export const mechanismExample=id=>MECHANISM_EXAMPLES.find(r=>r.id===id);
export const rigAssetControls=figure=>mechanismExample(figure._styk?.rigExample?.id)?.controls??[];
export function rigAssetControlValues(editor){
  const f=editor.figure,o=editor.object,values={};
  for(const c of rigAssetControls(f)){
    const i=f.segments.findIndex(s=>s.segment_id===c.handle),raw=c.channel==='angle'?o.angles[i]-animationRotation(f,o):o.len_flag?o.lengths[i]:f.segments[i].length;
    values[c.key]=(raw-c.offset)/c.scale;
  }
  return values;
}
export function rigAssetControlChange(editor,target){
  const c=rigAssetControls(editor.figure).find(c=>c.key===target.dataset.rigAsset),value=target.valueAsNumber;
  if(!c||!Number.isFinite(value)||value<c.min||value>c.max)throw new Error('Invalid test parameter.');
  const previous=editor.selectedJoint;editor.select(editor.selectedUid,editor.figure.segments.findIndex(s=>s.segment_id===c.handle));
  try{
    const raw=c.offset+value*c.scale+(c.channel==='angle'?animationRotation(editor.figure,editor.object):0);
    if(c.channel==='slide')editor.setConnectorPosition(raw);else editor.updateSegment(c.channel==='angle'?{angle_rad:raw}:{length:raw});
  }finally{editor.select(editor.selectedUid,previous);}
}
