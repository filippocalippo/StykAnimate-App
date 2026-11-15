/** Saved effect vocabulary and inspector metadata. Rendering never enters this module. */
const n=(label,value,min,max,step=.01,unit='')=>({label,default:value,min,max,step,unit,type:'number'});
const c=(label='Color',value=0x66ccff)=>({label,default:value,min:0,max:0xffffff,step:1,type:'color'});
const choice=(label,value,options,retired)=>({...n(label,value,0,options.length-1,1),discrete:true,options,...(retired?{retired:Object.freeze(retired)}:{})});
const toggle=(label,value=0)=>({...choice(label,value,['Off','On']),toggle:true});
/** A look chooser. `applies` holds each option's suggested values, set together
 * with the choice in the inspector so a new style starts from its own colours. */
const style=(options,applies,retired)=>({...choice('Style',0,options,retired),applies:applies.map(values=>Object.freeze(values))});
const spectrum=(...colors)=>({type:'linear',angle:0,stops:colors.map((color,i)=>({offset:i/(colors.length-1),color,opacity:1}))});
const center={centerX:n('Center X',.5,0,1,.01,'%'),centerY:n('Center Y',.5,0,1,.01,'%')};
const advanced=params=>Object.fromEntries(Object.entries(params).map(([k,v])=>[k,{...v,advanced:true}]));
// Auto glows on dark scenes and keeps colours solid on light ones.
const glowChoice=choice('Blend',0,['Auto','Glow','Solid']);
// Delay starts one effect of a group later, so combined effects can play in sequence.
// Playback speed runs the effect's own time faster or slower; each copy of an effect (on another figure, or a duplicated clip) plays its own pattern unless "Vary each copy" is off.
const generatorTiming={timeScale:n('Playback speed',1,.1,4,.05,'×'),delay:n('Start delay',0,0,600,1,'f'),step:choice('Animate on',0,['Ones (smooth)','Twos','Threes']),seed:{...n('Seed',1,0,65535,1),discrete:true},unique:toggle('Vary each copy',1)};
// Start running: continuous emission starts as if it had been running for a while. Auto does so for a clip that starts with the animation or has no end.
const prefill=choice('Start running',0,['Auto','Off','On']);
// Where an aura or explosion draws: as its style places each layer, or all of it behind or in front of the target.
const drawPlacement=choice('Draw',0,['Behind and in front','Behind target','In front of target']);
// Scene clips have no figure to follow; they emit at a stage position instead.
const scenePosition={x:{...n('Position X',.5,-1,2,.001,'%'),sceneOnly:true},y:{...n('Position Y',.5,-1,2,.001,'%'),sceneOnly:true}};
// What a Particles look brings when it is picked: its colour and the motion that makes a cloud of it read as what it is
// named (sparks arc and die, snow drifts down, flames lick upward, bubbles wobble and rise). Every look sets the same
// values, so nothing of the previous look stays. Petal, Leaf, Snowflake and Drop emit from a Line, which on the scene
// spans the whole stage: falling leaves, snow and rain (docs/engine/vfx.md, "Particles").
const lookMotion=values=>({rate:3,life:40,size:6,radius:0,speed:2,direction:-90,spread:60,gravity:0,drag:0,wind:0,turbulence:0,flow:0,swirl:0,spin:0,stretch:2,endSize:.4,variation:.4,fadeIn:.08,fade:.5,twinkle:0,glow:0,trail:0,outline:0,ground:0,bounce:0,layer:0,step:0,...values});
const fallingLeaves={shape:3,radius:0,rate:.6,life:260,size:6,speed:3,direction:-90,spread:140,gravity:.08,drag:.05,wind:.05,turbulence:40,flow:10,spin:6,endSize:1,variation:.5,fadeIn:.05,fade:.15};
const PARTICLE_LOOKS=[
 lookMotion({color:0x66ccff,rate:2.5,life:50,size:7,radius:16,speed:2,spread:80,gravity:-.03,drag:.02,flow:24,endSize:.3,variation:.5,fadeIn:.2,fade:.5,twinkle:.3,layer:1}),
 lookMotion({color:0xff9a2e,rate:5,life:24,size:3.5,speed:9,spread:140,gravity:.6,drag:.03,endSize:.3,variation:.6,fadeIn:0,fade:.3,ground:1,bounce:.4}),
 lookMotion({color:0x4fb3ff,rate:2.5,life:30,size:2.5,speed:4,spread:100,gravity:.25,drag:.02,endSize:.5,variation:.6,fadeIn:0,fade:.3}),
 lookMotion({color:0x7fd0ff,rate:.8,life:70,size:5,radius:10,speed:2,spread:50,gravity:-.02,drag:.02,turbulence:30,endSize:1.5,variation:.5,fadeIn:.1,fade:.06,layer:1}),
 lookMotion({color:0x9fdcff,rate:2,life:40,size:6,speed:7,spread:150,gravity:.35,drag:.02,spin:18,endSize:.8,variation:.6,fadeIn:0,fade:.25,twinkle:.4,ground:1,bounce:.25}),
 lookMotion({color:0x8c8a93,rate:2,life:80,size:16,speed:1.6,spread:30,gravity:-.05,drag:.03,flow:24,spin:.4,endSize:3.5,fadeIn:.15,fade:.55,layer:1}),
 lookMotion({color:0xffd75a,rate:2,life:30,size:8,radius:40,speed:2,spread:360,gravity:-.01,drag:.04,spin:3,endSize:.2,variation:.5,fadeIn:0,fade:.2,twinkle:.5}),
 lookMotion({color:0xffc070,rate:.5,life:90,size:16,radius:80,speed:.5,spread:360,gravity:-.005,drag:.01,flow:20,endSize:1.15,variation:.6,fadeIn:.35,fade:.5,layer:1}),
 lookMotion({color:0xff8a1a,rate:7,life:20,size:14,radius:6,speed:2,spread:30,gravity:-.08,drag:.03,flow:8,endSize:.35,fadeIn:.06,fade:.15}),
 lookMotion({color:0xf3f0ea,rate:.5,life:34,size:15,radius:10,speed:3.5,spread:140,gravity:-.06,drag:.03,endSize:.3,fadeIn:0,fade:0,outline:1,outlineColor:0x2a2530,outlineWidth:2,layer:1,step:1}),
 lookMotion({color:0xff7a1a,rate:2,life:18,size:15,radius:6,speed:2.2,spread:30,gravity:-.06,drag:.03,endSize:.2,fadeIn:0,fade:0,outline:1,outlineColor:0x3a160c,outlineWidth:1.6,step:1}),
 lookMotion({...fallingLeaves,color:0xd9822b}),
 lookMotion({...fallingLeaves,color:0xf49ac1}),
 lookMotion({color:0xeef6ff,shape:3,radius:0,rate:1,life:300,size:3.5,speed:3,direction:-90,spread:140,gravity:.07,drag:.05,wind:.03,turbulence:30,flow:10,spin:2,endSize:1,variation:.6,fadeIn:.05,fade:.1,outline:1,outlineColor:0x7f9bbd,outlineWidth:.8}),
 lookMotion({color:0x3d9be0,shape:3,radius:0,rate:6,life:90,size:2,speed:5,direction:-90,spread:60,gravity:.4,drag:.04,wind:.25,endSize:1,fadeIn:.02,fade:.1}),
 lookMotion({color:0xff4f7a,rate:1.2,life:45,size:6,speed:1.4,spread:50,gravity:-.02,drag:.02,turbulence:20,endSize:.6,fadeIn:0,fade:.3}),
 lookMotion({color:0xffd23c,rate:1,life:30,size:9,speed:5,spread:160,gravity:.25,drag:.02,spin:12,endSize:.5,fadeIn:0,fade:.25,outline:1,outlineColor:0x2a2010,outlineWidth:1.5,step:1}),
 lookMotion({color:0xffcc33,rate:4,life:30,size:3,speed:4,spread:90,gravity:.25,drag:.02,endSize:.34,fadeIn:0,fade:0,step:1}),
 lookMotion({color:0x8fd8ff,rate:3,life:5,size:12,radius:10,speed:16,spread:360,drag:.2,endSize:1,variation:.5,fadeIn:0,fade:.3,twinkle:.3,step:1}),
 lookMotion({color:0x9fb8ff,rate:2,life:50,size:12,speed:1.4,spread:60,gravity:-.03,drag:.02,flow:30,endSize:1.6,fadeIn:.2,fade:.5,layer:1}),
 lookMotion({color:0x6e625a,rate:1.5,life:60,size:4,speed:6,spread:100,gravity:.4,drag:.01,spin:10,endSize:1,variation:.6,fadeIn:0,fade:.15,ground:1,bounce:.3}),
 lookMotion({color:0x7bd13a,rate:2,life:50,size:5,speed:5,spread:120,gravity:.35,drag:.01,endSize:1.3,variation:.5,fadeIn:0,fade:.2,ground:1}),
 lookMotion({color:0xffd23c,rate:.6,life:8,size:18,radius:30,speed:.5,spread:360,endSize:.3,variation:.5,fadeIn:0,fade:.3,step:1}),
];
// Looks whose particles turn (round ones, lightning flashes and pixels never do), and those drawn from a noise material (shading).
// The cells a block layer's Break or Place names (docs/BLOCKS.md "Breaking, placing and drops"): its top-left cell in the
// layer's own cell coordinates and how many cells it covers, set by the tool that makes the clip, never shown.
const cell=(label,min,max,value)=>({...n(label,value,min,max,1),discrete:true,hidden:true});
const blockCells={x:cell('Cell X',-65536,65535,0),y:cell('Cell Y',-65536,65535,0),width:cell('Width',1,8,1),height:cell('Height',1,8,1)};
const turningLooks=[1,4,5,6,8,9,10,11,12,13,14,15,16,19,20,21,22],shadedLooks=[5,8,19];
export const VFX_REGISTRY={
 turbulence:{name:'Turbulent displacement',category:'Distort',icon:'turbulence',params:{amount:n('Amount',12,0,128,1,'px'),size:n('Scale',48,4,512,1,'px'),evolution:n('Evolution',0,-10000,10000,.05),detail:{...n('Detail',3,1,4,1),discrete:true},seed:{...n('Seed',1,0,65535,1),discrete:true},speed:n('Speed',0,-1,1,.01,'/f')}},
 tint:{name:'Tint',category:'Color',icon:'tint',params:{color:c(),mix:n('Mix',.5,0,1,.01,'%'),blend:choice('Blend',0,['Normal','Multiply','Screen','Overlay','Color','Add'])}},
 glow:{name:'Glow',category:'Light',icon:'glow',params:{color:c('Halo color'),radius:n('Radius',12,0,128,1,'px'),intensity:n('Intensity',.8,0,3),mode:choice('Placement',0,['Outer','Inner','Both']),...advanced({spread:n('Spread',0,0,64,1,'px'),falloff:n('Falloff',1,.2,4),coreColor:c('Core color',0xffffff),coreMix:n('Core mix',0,0,1,.01,'%'),blend:choice('Blend',0,['Normal','Add','Screen']),source:choice('Glow from',0,['Color','Artwork'])})}},
 outline:{name:'Outline',category:'Light',icon:'outline',params:{color:c('Color',0x111111),width:n('Width',3,0,64,1,'px'),opacity:n('Opacity',1,0,1,.01,'%'),mode:choice('Placement',0,['Outside','Inside','Center']),rounded:toggle('Rounded',1),only:toggle('Outline only'),softness:n('Softness',0,0,1,.01,'%')}},
 shadow:{name:'Shadow',category:'Light',icon:'shadow',params:{color:c('Color',0),radius:n('Softness',8,0,128,1,'px'),offsetX:n('Offset X',8,-256,256,1,'px'),offsetY:n('Offset Y',8,-256,256,1,'px'),opacity:n('Opacity',.5,0,1,.01,'%'),spread:n('Spread',0,0,64,1,'px'),mode:choice('Placement',0,['Outer','Inner'])}},
 blur:{name:'Blur',category:'Blur',icon:'blur',params:{mode:choice('Mode',0,['Gaussian','Directional','Zoom','Radial']),radius:n('Radius',4,0,128,1,'px'),angle:{...n('Angle',0,-180,180,1,'°'),when:{mode:[1]}},...Object.fromEntries(Object.entries(center).map(([k,v])=>[k,{...v,when:{mode:[2,3]}}]))}},
 grade:{name:'Color grading',category:'Color',icon:'grade',params:{exposure:n('Exposure',0,-5,5,.05,'EV'),contrast:n('Contrast',1,0,3),saturation:n('Saturation',1,0,3),temperature:n('Temperature',0,-1,1),...advanced({tint:n('Tint',0,-1,1),shadows:n('Shadows',0,-1,1),highlights:n('Highlights',0,-1,1),gamma:n('Gamma',1,.1,4),hue:n('Hue',0,-180,180,1,'°')})}},
 pixelate:{name:'Pixelate',category:'Texture',icon:'pixelate',params:{size:n('Cell width',8,1,128,1,'px'),linked:toggle('Link dimensions',1),sizeY:{...n('Cell height',8,1,128,1,'px'),when:{linked:[0]}},...advanced({offsetX:n('Grid X',0,-128,128,1,'px'),offsetY:n('Grid Y',0,-128,128,1,'px')})}},
 noise:{name:'Noise',category:'Texture',icon:'noise',params:{amount:n('Amount',.12,0,1,.01,'%'),size:n('Grain size',1,1,64,1,'px'),colored:toggle('Color grain'),pattern:choice('Pattern',0,['Grain','Clouds']),...advanced({contrast:n('Contrast',1,0,4),softness:n('Softness',0,0,1,.01,'%'),seed:{...n('Seed',1,0,65535,1),discrete:true},phase:n('Evolution',0,0,1000000,.1),speed:n('Speed',0,0,1,.01,'%')})}},
 vignette:{name:'Vignette',category:'Color',icon:'vignette',params:{amount:n('Amount',.4,0,1,.01,'%'),softness:n('Softness',.6,.01,1,.01,'%'),color:c('Color',0),...advanced({...center,roundness:n('Roundness',1,0,1,.01,'%'),aspect:n('Aspect',1,.2,5),radius:n('Radius',1,.1,2)})}},
 dissolve:{name:'Dissolve',category:'Distort',icon:'dissolve',params:{progress:n('Progress',.35,0,1,.01,'%'),size:n('Pattern scale',24,1,256,1,'px'),edge:n('Edge width',.08,0,.5,.01,'%'),color:c('Edge color',0xff8800),softness:n('Softness',.03,.001,.2),seed:{...n('Seed',1,0,65535,1),discrete:true},directional:n('Wipe',0,0,1,.01,'%'),angle:n('Wipe angle',0,-180,180,1,'°')}},
 rgbSplit:{name:'RGB split',category:'Distort',icon:'rgbSplit',params:{amount:n('Amount',6,0,128,1,'px'),angle:n('Angle',0,-180,180,1,'°'),...advanced({red:n('Red offset',1,-2,2),green:n('Green offset',0,-2,2),blue:n('Blue offset',-1,-2,2)})}},
 wave:{name:'Wave distortion',category:'Distort',icon:'wave',params:{strength:n('Strength',8,0,128,1,'px'),wavelength:n('Wavelength',64,4,512,1,'px'),angle:n('Angle',0,-180,180,1,'°'),phase:n('Phase',0,-360,360,1,'°'),speed:n('Speed',0,-90,90,.5,'°/f')}},
 shockwave:{name:'Shockwave',category:'Distort',icon:'shockwave',scene:true,params:{radius:n('Radius',80,0,2000,1,'px'),thickness:n('Thickness',24,1,256,1,'px'),strength:n('Strength',12,-128,128,1,'px'),...advanced({...center,falloff:n('Falloff',1,.2,4)})}},
 bloom:{name:'Bloom',category:'Light',icon:'bloom',params:{threshold:n('Threshold',.65,0,1,.01,'%'),softness:n('Soft knee',.2,.001,1,.01,'%'),radius:n('Radius',16,0,128,1,'px'),intensity:n('Intensity',.8,0,3),color:c('Color',0xffffff)}},
 lightSweep:{name:'Light sweep',category:'Light',icon:'lightSweep',params:{position:n('Position',.5,-.5,1.5,.01,'%'),angle:n('Angle',25,-180,180,1,'°'),width:n('Width',.2,.01,1,.01,'%'),softness:n('Softness',.6,.01,1,.01,'%'),intensity:n('Intensity',.8,0,3),color:c('Color',0xffffff),speed:n('Speed',0,-.2,.2,.001,'/f'),loop:toggle('Loop',1)}},
 crt:{name:'CRT / scanlines',category:'Texture',icon:'crt',scene:true,params:{amount:n('Scanlines',.25,0,1,.01,'%'),spacing:n('Line spacing',3,1,32,1,'px'),curvature:n('Curvature',0,0,.5),...advanced({chromatic:n('RGB fringe',0,0,16,1,'px'),phase:n('Phase',0,-32,32,.1,'px'),color:c('Line color',0),roll:n('Roll',0,-16,16,.1,'px/f')})}},
 // Generators create artwork instead of filtering it. They only live in effect
 // clips; the engine compiles and draws them.
 particles:{name:'Particles',category:'Generate',icon:'particles',generator:true,params:{emission:choice('Emission',0,['Continuous','Burst']),rate:{...n('Rate',6,0,200,.1,'/f'),when:{emission:[0]}},count:{...n('Count',40,1,5000,1),when:{emission:[1]}},life:n('Lifetime',30,1,300,1,'f'),
  look:{...choice('Look',0,['Soft glow','Spark','Dot','Ring','Shard','Smoke','Star','Bokeh','Flame','Cartoon cloud','Cartoon flame','Leaf','Petal','Snowflake','Drop','Heart','Cartoon star','Pixel','Lightning','Wisp','Rock','Splat','Burst'],[11]),applies:PARTICLE_LOOKS.map(values=>Object.freeze(values))},
  color:c('Color',0x66ccff),size:n('Size',6,.5,400,.5,'px'),speed:n('Speed',3,0,120,.1,'px/f'),direction:n('Direction',-90,-180,180,1,'°'),spread:n('Spread',60,0,360,1,'°'),gravity:n('Gravity',0,-3,3,.01),
  ...advanced({shape:choice('Emit from',0,['Target point','Circle','Body','Line']),radius:n('Emitter size',0,0,4000,1,'px'),endSize:n('End size',.4,0,5,.01,'×'),sizeMode:choice('Size over life',0,['Auto','Grow or shrink','Puff out','Pop','Flicker']),variation:n('Variation',.4,0,1,.01,'%'),
   drag:n('Drag',0,0,.5,.005),wind:n('Wind',0,-2,2,.01),gravityAngle:n('Gravity direction',90,-180,180,1,'°'),turbulence:n('Turbulence',0,0,300,1,'px'),flow:n('Flow',0,0,300,1,'px'),swirl:n('Swirl',0,-30,30,.1,'°/f'),
   rotation:{...choice('Rotation',0,['Auto','Random','Follow motion','Upright','None']),when:{look:turningLooks}},spin:{...n('Spin',0,-45,45,.5,'°/f'),when:{look:turningLooks}},stretch:{...n('Streak length',2,0,20,.1),when:{look:[1,14]}},
   fadeIn:n('Fade in',.08,0,1,.01,'%'),fade:n('Fade out',.5,0,1,.01,'%'),twinkle:n('Twinkle',0,0,1,.01,'%'),shading:{...n('Shading',1,0,1,.01,'%'),when:{look:shadedLooks}},glow:n('Glow halo',0,0,2,.01),trail:{...n('Motion trail',0,0,6,1),discrete:true},
   outline:toggle('Outline'),outlineColor:{...c('Outline color',0x16121c),when:{outline:[1]}},outlineWidth:{...n('Outline width',2,0,24,.1,'px'),when:{outline:[1]}},
   colorMode:choice('Color mode',0,['Over lifetime','Random per particle']),blend:choice('Blend',0,['Auto','Glow','Solid']),space:choice('Particles',0,['Leave a trail','Follow target']),ground:toggle('Land on ground'),bounce:{...n('Bounce',0,0,1,.01,'%'),when:{ground:[1]}},layer:choice('Draw',0,['In front of target','Behind target']),prefill:{...prefill,when:{emission:[0]}},...generatorTiming,...scenePosition})}},
 aura:{name:'Aura',category:'Generate',icon:'aura',generator:true,params:{style:style(['Fire','Electric','Shadow','Holy','Ice','Wind','Cartoon','Spirit'],[{color:0xffc93c},{color:0x6fd8ff},{color:0x8a4dff},{color:0xffe7a0},{color:0x9fe6ff},{color:0xb8f0d0},{color:0xffb000,step:1},{color:0x7fd7ff}]),
  color:c('Color',0xffc93c),intensity:n('Intensity',1,0,3),height:n('Height',1,.2,3),width:n('Width',1,.2,3),density:n('Density',1,.1,4),turbulence:{...n('Turbulence',1,0,3),when:{style:[0,1,2,3,4,5,7]}},dust:toggle('Ground effect'),...advanced({flames:toggle('Main layer',1),glow:toggle('Body glow',1),embers:toggle('Particles',1),trail:toggle('Trail when moving',1),blend:glowChoice,layer:drawPlacement,prefill,...generatorTiming})}},
 beam:{name:'Energy beam',category:'Generate',icon:'beam',generator:true,params:{style:style(['Energy','Laser','Cartoon','Spiral','Lightning','Fire breath'],[
   {color:0x4fd2ff,width:16,wobble:1,charge:12,travel:6,arcs:3},{color:0xff3148,width:6,wobble:0,charge:6,travel:2,arcs:0},{color:0xffd23c,width:22,wobble:.6,charge:10,travel:5,arcs:0,step:1},
   {color:0xb06bff,width:18,wobble:.8,charge:12,travel:6,arcs:2},{color:0xa47cff,width:7,wobble:2.4,charge:0,travel:2,arcs:6},{color:0xff7a1a,width:26,wobble:1,charge:4,travel:8,arcs:0}],[3]),
  color:c('Color',0x4fd2ff),width:n('Width',16,1,200,1,'px'),intensity:{...n('Intensity',1,0,3),when:{style:[0,1,3,4,5]}},charge:n('Charge time',12,0,120,1,'f'),travel:{...n('Travel time',6,1,60,1,'f'),when:{style:[0,1,2,3,4]}},wobble:{...n('Wobble',1,0,3),when:{style:[0,2,3,4,5]}},aimX:{...n('Aim X',.9,-1,2,.001,'%'),when:{aimUid:[0]}},aimY:{...n('Aim Y',.5,-1,2,.001,'%'),when:{aimUid:[0]}},aimUid:{...n('Aim figure',0,0,4294967295,1),discrete:true,hidden:true},aimHandle:{...n('Aim node',0,0,65535,1),discrete:true,hidden:true},...advanced({arcs:{...n('Lightning arcs',3,0,8,1),discrete:true,when:{style:[0,3,4]}},strands:{...toggle('Spiral strands'),when:{style:[0,3]}},sparks:{...n('Sparks',1,0,4),when:{style:[0,1,2,3,4,5]}},chargeParticles:{...toggle('Charge particles',1),when:{style:[0,1,2,3,4]}},orb:{...toggle('Muzzle glow',1),when:{style:[0,1,2,3,5]}},splash:{...toggle('Impact splash',1),when:{style:[0,1,2,3,4]}},layer:choice('Draw',0,['In front of target','Behind target']),blend:{...glowChoice,when:{style:[0,1,3,4,5]}},prefill:choice('Start firing',0,['Auto','Off','On']),...generatorTiming,...scenePosition})}},
 smoke:{name:'Smoke',category:'Generate',icon:'smoke',generator:true,params:{style:style(['Soft','Thick','Steam','Cartoon','Dust'],[{color:0x8a8794,step:0},{color:0x4a4650,step:0},{color:0xe8eef2,step:0},{color:0xd9d6e0,step:1},{color:0xb49a7c,step:0}],[1,2]),
  color:c('Color',0x8a8794),amount:n('Amount',3,0,60,.1,'/f'),size:n('Puff size',24,2,400,1,'px'),opacity:n('Opacity',1,0,1,.01,'%'),rise:n('Rise',1.2,-6,12,.05,'px/f'),direction:n('Direction',-90,-180,180,1,'°'),wind:n('Wind',0,-10,10,.05,'px/f'),life:n('Lifetime',60,4,400,1,'f'),
  ...advanced({emission:choice('Emission',0,['Continuous','Burst']),count:{...n('Count',16,1,400,1),when:{emission:[1]}},spread:n('Emitter size',12,0,2000,1,'px'),growth:n('Growth',3,.2,8,.05,'×'),turbulence:n('Turbulence',1,0,4),shading:n('Shading',1,0,1,.01,'%'),
   space:choice('Smoke',0,['Leave a trail','Follow target']),layer:choice('Draw',0,['In front of target','Behind target']),prefill:{...prefill,when:{emission:[0]}},...generatorTiming,...scenePosition})}},
 // A block layer's Break and Place: generated, but drawn from the layer's own world by the engine (styk_eval::vfx::blocks), on a
 // layer target only. The block tools make them with the key where their blocks change; the catalogue never offers them.
 blockBreak:{name:'Break',category:'Blocks',icon:'blockBreak',generator:true,block:true,params:{...blockCells,pieces:{...n('Pieces',16,0,16,1),discrete:true},drop:toggle('Drop',1),collector:{...n('Collected by',0,0,4294967295,1),discrete:true,hidden:true}}},
 blockPlace:{name:'Place',category:'Blocks',icon:'blockPlace',generator:true,block:true,params:{...blockCells,puff:toggle('Puff')}},
 explosion:{name:'Explosion',category:'Generate',icon:'explosion',generator:true,params:{style:style(['Fireball','Cartoon','Plasma','Smoke bomb','Mushroom cloud','Firework','Electric','Magic','Dust','Pixel'],[
   {color:0xff8a2a,step:0},{color:0xff9d2a,step:1},{color:0x5ad8ff,step:0},{color:0x8d8a99,step:0},{color:0xff7a2a,step:0},{color:spectrum([255,80,120],[255,200,60],[90,220,130],[70,170,255],[190,110,255]),step:0},
   {color:0x7fc8ff,step:0},{color:0xd67bff,step:0},{color:0xb49a7c,step:0},{color:0xff7a2a,step:1}],[2,3]),
  color:c('Color',0xff8a2a),size:n('Size',1,.2,5),intensity:{...n('Intensity',1,0,3),when:{style:[0,2,4,5,6,7]}},density:n('Density',1,.1,4),debris:{...n('Debris',1,0,4),when:{style:[0,1,2,3,4,6,7,8,9]}},smoke:n('Smoke',1,0,4),sparks:toggle('Sparks',1),dust:{...toggle('Ground dust',1),when:{style:[0,1,2,3,4,6,7,8,9]}},...advanced({flash:{...toggle('Flash',1),when:{style:[0,1,2,4,5,6,7,9]}},ring:toggle('Shockwave ring',1),fireball:toggle('Core blast',1),blend:{...glowChoice,when:{style:[0,2,4,5,6,7]}},layer:drawPlacement,...generatorTiming,...scenePosition})}},
};
for(const definition of Object.values(VFX_REGISTRY)){definition.params={effectStrength:n(definition.generator?'Opacity':'Effect strength',1,0,1,.01,'%'),...definition.params};for(const p of Object.values(definition.params))Object.freeze(p);Object.freeze(definition.params);Object.freeze(definition);}Object.freeze(VFX_REGISTRY);
export const isGeneratorType=type=>Boolean(VFX_REGISTRY[type]?.generator);
/** A block layer's Break or Place: only on a layer target, which takes nothing else. */
export const isBlockEffectType=type=>Boolean(VFX_REGISTRY[type]?.block);
const VFX_SCENE_TYPES=new Set(['tint','blur','grade','pixelate','noise','vignette','dissolve','rgbSplit','wave','shockwave','bloom','lightSweep','crt','turbulence','particles','beam','explosion','smoke']);
export const effectAvailable=(type,scene)=>scene?VFX_SCENE_TYPES.has(type):!VFX_REGISTRY[type]?.scene&&type!=='vignette'&&!VFX_REGISTRY[type]?.block;
