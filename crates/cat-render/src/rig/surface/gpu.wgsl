// Keep layouts in sync with gpu.rs. Coordinates are in the same projected
// texels as Surface. All color math is in the original 0..255 palette.
struct Scene {
    coat: u32, side: u32, grid: u32, tile: u32,
    center: vec4f, // screen center, texels per model unit, outline
    view: vec4f,   // elevation sin/cos, spinner opacity, rear layer active
    base: vec4f,
    rim: vec4f,
    decals: vec4u,
    head: vec4f,
    pelvis: vec4f,
    back: vec4f,
    spine: vec4f,
    head_inverse: mat3x3f,
    ears: array<mat3x3f, 2>,
    tail: array<vec4f, 13>,
    tail_frame: array<mat3x3f, 13>,
    legs: array<array<vec4f, 5>, 4>,
    bands: array<array<vec4f, 2>, 5>,
}

struct Shape {
    center: vec2f,
    extent: vec2f,
    inv: mat2x2f,
    slope: vec2f,
    depth: f32,
    chord: f32,
    part: u32,
    along: f32,
    fade: f32,
    alpha: f32,
}

struct Pixel {
    depth: f32,
    edge: f32,
    part: u32,
    along: f32,
    shadow: f32,
}

const BODY = 0u;
const HEAD = 1u;
const RUFF = 2u;
const EAR = 3u;
const TAIL = 4u;
const LEG = 5u;
const MAINE = 1u;
const ORANGE = 2u;
const TUXEDO = 3u;
const CALICO = 4u;
const SIAMESE = 5u;

@group(0) @binding(0) var<storage,read> s: Scene;
@group(0) @binding(1) var<storage,read> shapes: array<Shape>;
@group(0) @binding(2) var<storage,read> bins: array<u32>;
@group(0) @binding(3) var<storage,read_write> field: array<Pixel>;
@group(0) @binding(4) var<storage,read_write> output: array<u32>;
@group(0) @binding(5) var front: texture_2d<f32>;
@group(0) @binding(6) var rear: texture_2d<f32>;

fn ease(v: f32) -> f32 {
    let t = clamp(v, 0., 1.);
    return t*t*(3.-2.*t);
}

fn sq(v: f32) -> f32 { return v*v; }

@compute @workgroup_size(8,8)
fn raster(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(s.side)) { return; }
    let tile = id.y / s.tile * s.grid + id.x / s.tile;
    let end = bins[tile+1u];
    let scale = s.center.z;
    let longhair = s.coat == MAINE;
    var p = Pixel(-1e4, -1e4, BODY, 0., 0.);
    for (var j = bins[tile]; j < end; j++) {
        let e = shapes[bins[j]];
        let d = (vec2f(id.xy)-e.center)/scale;
        if e.fade > 0. {
            let distance = length(vec2f(d.x, d.y / s.view.x));
            let opacity = ease(0.5 + (e.depth-distance)/(2.*e.fade))*0.16*e.alpha;
            p.shadow = max(p.shadow, opacity);
            continue;
        }
        let grad = e.inv*d;
        let norm = dot(grad,d);
        var edge = min(e.extent.x,e.extent.y)/scale - 6.6;
        if norm >= 1e-5 {
            edge = (1.-sqrt(norm))*sqrt(norm/dot(grad,grad));
        }
        let hit = longhair && p.edge < 0. && edge >= 0.;
        p.edge = max(edge,p.edge);
        if edge < -2. || (longhair && p.edge >= 0. && edge < 0.) { continue; }
        let near = e.depth + dot(e.slope,d) + e.chord*sqrt(max(0.,1.-norm));
        if hit || near > p.depth {
            p.depth = near;
            p.part = e.part;
            p.along = e.along;
        }
    }
    field[id.y*s.side+id.x] = p;
}

fn contour(p: Pixel, i: u32, y: u32) -> f32 {
    if p.edge < -5.5 || p.edge >= 2.5 || y < 9u || y >= s.side-9u { return p.edge; }
    var weights = array<f32,5>(1.,4.,6.,4.,1.);
    var sum = 0.;
    for (var row = 0u; row < 5u; row++) {
        let offset = i + row*4u*s.side - 8u*s.side - 8u;
        for (var col = 0u; col < 5u; col++) {
            sum += weights[row]*weights[col]*max(-6.6,field[offset+col*4u].edge);
        }
    }
    var w = 1.;
    if p.part == TAIL || p.part == RUFF { w = 0.24; }
    if p.part == EAR {
        if s.coat == MAINE && p.along > 0.85 { w = 0.32; }
        if p.along < 0.12 { w = 0.48; }
    }
    return p.edge + clamp((sum/256.-p.edge)*w, -0.85, 1.6);
}

fn light_sample(p: Pixel, i: u32) -> vec2f {
    let other = field[i];
    let dz = other.depth - p.depth;
    let slope = select(0., ease(other.edge)*ease((9.-abs(dz))*0.25), p.part == other.part);
    return vec2f(dz*slope, (1.-slope)*ease((dz-0.8)*0.15));
}

fn light(p: Pixel, i: u32, rgb: vec3f) -> vec3f {
    let l = light_sample(p,i-6u);
    let r = light_sample(p,i+6u);
    let t = light_sample(p,i-6u*s.side);
    let b = light_sample(p,i+6u*s.side);
    let shine = (r.x-l.x)*1.65 + (b.x-t.x)*2.9;
    return rgb*(1.-0.076*t.y-0.039*l.y-0.027*r.y) + 0.63*clamp(shine,-15.,14.);
}

fn seam(p: Pixel, i: u32) -> f32 {
    let q = field[i];
    if q.part == p.part || q.edge <= 0. ||
        (q.part == HEAD && p.part == EAR) || (q.part == EAR && p.part == HEAD) {
        return 0.;
    }
    return ease((p.depth-q.depth-3.)/8.);
}

fn orange(p: Pixel, pos: vec3f, v: vec3f) -> f32 {
    if p.part == HEAD {
        let x = abs(v.x);
        let brow = min(x, abs(x-7.));
        let forehead = ease((2.15-brow)*1.4) * ease((v.y-9.)*0.25)
            * ease((v.z+2.)*0.25) * (1.-s.view.z);
        let rear_x = 10.6 - 0.09*v.y;
        let stripe = select(
            ease((2.25-abs(x-rear_x))*1.1)*ease((v.y-5.)*0.2)*ease((-v.z-5.)*0.22),
            ease((2.45-x)*1.1)*ease((v.y-2.)*0.22)*ease((-v.z-3.)*0.22), x<4.);
        let cheek = v.y - 0.39*v.z+4.3;
        let whiskers = ease((1.75-abs(abs(cheek)-2.45))*1.2)
            * ease((x-19.5)*0.65)*ease((v.z+1.)*0.32);
        return max(max(forehead,stripe),whiskers);
    }
    if p.part == BODY {
        var ink = 0.;
        for (var j=0u; j<5u; j++) {
            let a = s.bands[j][0];
            let b = s.bands[j][1];
            let d = pos-a.xyz;
            let along = abs(dot(d,b.xyz));
            if along <= a.w + 0.25 {
                let height = dot(d,s.back.xyz)/max(length(d),1e-6);
                let taper = sqrt(ease((height-b.w)*1.5));
                ink = max(ink,ease((a.w*taper-along)*1.9+0.5)*ease(taper*4.));
            }
        }
        return ink;
    }
    if p.part >= LEG {
        let j = p.part-LEG;
        let paw = s.legs[j][0];
        let d = pos-paw.xyz;
        let u = dot(d,s.legs[j][3].xyz);
        return ease(1.55-abs(abs(u-6.5)-2.6))*ease((paw.w-7.)/6.)*
            ease(dot(d,s.legs[j][4].xyz)/4.);
    }
    if p.part == TAIL {
        let segment = p.along*12.;
        let k = segment-2.5;
        let t = k-floor(k/2.2)*2.2;
        return select(0.,1.,segment>10.6 || (segment>1.8 && min(t,2.2-t)<0.4));
    }
    return 0.;
}

const PEARL = vec3f(254.,249.,239.);
const MIST = vec3f(224.,221.,219.);
const SMOKE = vec3f(117.,111.,119.);
const CHARCOAL = vec3f(67.,60.,71.);

fn band(d: f32, radius: f32, feather: f32) -> f32 {
    return ease(0.5+(radius-abs(d))/feather);
}

fn ear_fur(local: vec3f, along: f32) -> vec3f {
    let base = vec3f(select(15.,-15.,local.x<0.),10.,-2.);
    let v = s.ears[select(0u,1u,local.x<0.)]*(local-base);
    let t = clamp(v.y/23.,0.,1.);
    let x = v.x - 6.8*t;
    let shell = ease((v.z+0.45)*0.45);
    let fur = mix(SMOKE,MIST,0.65*shell+0.17*t);
    let lining = ease((8.7-7.7*t*t-abs(x))*0.58)*ease((v.y-2.)*0.29)
        *ease((23.-v.y)*0.45)*shell;
    let pink = mix(vec3f(216.,144.,140.),vec3f(255.,208.,200.),ease((v.y-4.)/15.));
    let fan = max(12.-0.22*sq(x+1.),9.5-0.23*sq(x-4.));
    let white = select(shell*ease((fan-v.y+0.8)/1.6),0.92,along<0.);
    return mix(s.base.xyz,mix(mix(fur,pink,lining),PEARL,white),ease((v.y+1.7)/8.));
}

fn silver_face(v: vec3f) -> vec3f {
    let x = abs(v.x);
    let y = v.y;
    let z = v.z;
    let forward = ease((z-1.)*0.12);
    var fur = mix(MIST,s.base.xyz,0.08+0.78*ease((y+2.)/16.));
    let rise = ease((y-5.)/13.);
    let crown = band(x,0.65+1.43*rise,1.46)*ease((y-4.)/2.8);
    let temple = band(x-5.8-rise*3.4,0.6+1.5*rise,1.65)*ease((y-6.4)/3.);
    fur = mix(fur,CHARCOAL,max(crown,temple)*ease((z+13.)/13.)*0.56);
    let eye = vec2f((x-9.5)/6.4,(y-1.-0.2*(x-9.5))/5.15);
    let rim = ease((1.28-length(eye))*4.8)*forward;
    let cheek = y-0.22*(x-14.)+0.14*(z-18.);
    let line = max(band(cheek-2.2,1.22,1.53),0.68*band(cheek+3.8,1.24,1.7));
    fur = mix(fur,SMOKE,0.27*band(cheek+4.,3.8,5.)*ease((x-4.)/10.)*forward);
    fur = mix(fur,PEARL,rim);
    fur = mix(fur,CHARCOAL,line*ease((x-13.)/3.)*ease((z+3.)/11.)*0.54);
    let bridge = x-4.4-y*0.17;
    let side = band(bridge,0.68,2.3)*ease((2.-y)/3.);
    let shaft = ease((5.-x)/3.5)*ease((5.-y)/10.);
    let lower = forward*ease((y+10.5)/3.);
    fur = mix(fur,vec3f(151.,134.,128.),shaft*lower);
    fur = mix(fur,CHARCOAL,side*lower*0.7);
    let muzzle = vec2f((x-7.)/8.1,(y+10.9)/6.7);
    let pad = ease((1.16-length(muzzle))*1.65);
    let bib = ease((-y-6.)/8.);
    let white = max(pad,bib)*ease((bridge+1.8)/3.+bib)*forward;
    let jaw = ease((-y-11.)/8.)*forward;
    let chin = band(y+13.7,0.6,2.7)*band(x,6.,6.)*forward;
    let plane = mix(fur,PEARL,white)-20.*jaw-23.*chin;
    let ridge = ease((y+8.-0.2*x)*0.4)*ease((5.-x)/2.);
    let pads = mix(PEARL,vec3f(178.,158.,152.),ridge)-19.*ease((-y-11.5)*0.4);
    return mix(plane,pads,ease((z-19.)/3.));
}

fn ruff(v: vec3f) -> vec3f {
    let x = abs(v.x);
    let y = v.y;
    let bib = min(min(-24.+0.21*x*x,-21.+0.16*sq(x-8.)),
        min(-18.+0.13*sq(x-15.),-14.+0.09*sq(min(x,25.)-22.)));
    let collar = ease((y-bib+0.3*v.z)/1.8)*ease((v.z+7.)/13.);
    let cape = ease((x-3.-v.z*0.52)/22.);
    let silver = mix(MIST,s.base.xyz,ease((y+22.)/20.));
    return mix(mix(PEARL,silver,0.41+0.58*cape),PEARL,0.96*collar)
        -21.*ease((-y-22.+0.5*x)/11.)+14.*ease((-y-32.+0.7*x)/5.);
}

fn stockings(j: u32, pos: vec3f) -> vec3f {
    let paw = s.legs[j][0];
    let toe_dir = s.legs[j][2].xyz;
    let axis = s.legs[j][3].xyz;
    let d = pos-paw.xyz;
    let u = dot(d,axis);
    let across = dot(d,cross(toe_dir,axis));
    let outside = select(across,-across,j%2u==0u);
    let h = max(u,length(d)-5.);
    let sweep = h-0.43*outside-0.029*outside*outside;
    let stripe = max(0.74*band(sweep-8.4,1.45,2.3),band(sweep-15.7-0.15*outside,2.35,2.6))
        *ease((outside+5.3)/8.);
    let fur = mix(mix(MIST,s.base.xyz,ease(u/17.)),CHARCOAL,0.49*stripe);
    let sock = ease((select(9.,7.,j<2u)-h-0.38*outside)/2.5);
    let toe = dot(pos-s.legs[j][1].xyz,toe_dir);
    let cut = band(abs(across)-1.5,0.24,0.8)*ease((toe-3.6)/3.)*sock;
    let join = ease((u-paw.w+9.)/10.);
    return mix(mix(fur,PEARL,sock)-33.*cut,PEARL,select(0.34,0.82,j<2u)*join);
}

fn tail_at(i: u32, pos: vec3f) -> vec3f {
    return s.tail_frame[i]*(pos-s.tail[i].xyz);
}

fn plume(pos: vec3f, along: f32) -> vec3f {
    let node = u32(round(along*12.));
    let i = select(min(node,11u),max(1u,node)-1u,tail_at(node,pos).z<0.);
    let a = tail_at(i,pos);
    let b = tail_at(i+1u,pos);
    let t = a.z/max(a.z-b.z,0.5);
    let v = mix(a,b,clamp(t,0.,1.));
    let u = ((f32(i)+t)*(63./12.)-0.25*v.x+0.33*abs(v.y))/63.;
    let dark = max(0.61*band(u-0.39,0.09,0.072),ease((u-0.67)/0.075));
    return mix(s.base.xyz,CHARCOAL,0.08+0.61*dark)+0.75*v.y;
}

fn silver_tabby(p: Pixel, pos: vec3f, v: vec3f, height: f32) -> vec3f {
    if p.part == EAR { return ear_fur(v,p.along); }
    if p.part == HEAD || p.part == RUFF {
        let cheek = ease((abs(v.x)-13.)/9.);
        let join = ease((1.21-length(v/vec3f(26.,20.,21.5)))*5.)*ease((v.y+16.-cheek*9.)*0.16);
        return mix(ruff(v),silver_face(v),join);
    }
    if p.part >= LEG { return stockings(p.part-LEG,pos); }
    if p.part == TAIL { return plume(pos,p.along); }
    let offset = pos-s.pelvis.xyz;
    let along = dot(offset,s.spine.xyz);
    let x = abs(dot(offset,cross(s.back.xyz,s.spine.xyz)));
    let dorsal = max(band(x,4.,3.),band(x-11.+0.13*along,2.4,3.));
    let back = dorsal*ease((height-5.)/10.);
    let curve = height-0.03*sq(along-12.);
    let marble = band(curve-1.,2.3,2.8)*ease((x-8.)/6.);
    return mix(mix(s.base.xyz,CHARCOAL,0.53*max(back,marble*0.79)),PEARL,ease((1.-height)/9.));
}

fn color(p: Pixel, pos: vec3f) -> vec3f {
    let v = s.head_inverse*(pos-s.head.xyz);
    let h = dot(pos-s.pelvis.xyz,s.back.xyz);
    if s.coat == MAINE {
        return mix(silver_tabby(p,pos,v,h),SMOKE,(1.-ease(p.edge/1.45))*0.42);
    }
    if s.coat == ORANGE { return mix(s.base.xyz,vec3f(197.,95.,20.),orange(p,pos,v)); }
    if s.coat == TUXEDO && ((p.part==HEAD && v.y < -6. && abs(v.x)<6.-v.y*0.48 && v.z>0.) ||
        (p.part==BODY && h < -5.) || (p.part>=LEG && p.along>0.8)) {
        return vec3f(250.,249.,245.);
    }
    if s.coat == SIAMESE && ((p.part==HEAD && v.z>10.) || p.part==EAR || p.part==TAIL ||
        (p.part>=LEG && p.along>0.65)) { return vec3f(74.,52.,40.); }
    if s.coat == CALICO {
        let face = p.part==EAR || p.part==HEAD;
        if (face && v.x < -4. && v.y>0.) || (p.part==BODY && distance(pos,s.pelvis.xyz)<17.) {
            return vec3f(236.,139.,50.);
        }
        if (face && v.x>5. && v.y>4.) || p.part==TAIL || p.part==LEG+3u {
            return vec3f(44.,38.,46.);
        }
    }
    return s.base.xyz;
}

@compute @workgroup_size(8,8)
fn shade(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(s.side)) { return; }
    let i = id.y*s.side+id.x;
    let p = field[i];
    let edge = contour(p,i,id.y);
    let border = clamp((edge+s.center.w)*s.center.z+0.5,0.,1.);
    let coverage = clamp(edge*s.center.z+0.5,0.,1.);
    var rgb = vec3f(246.,246.,243.);
    if coverage > 0. {
        let xy = (vec2f(id.xy)+0.5-s.center.xy)/s.center.z;
        let pos = vec3f(xy.x,p.depth*s.view.x-xy.y*s.view.y,xy.y*s.view.x+p.depth*s.view.y);
        var fur = color(p,pos);
        if s.coat == MAINE && all(id.xy>=vec2u(6u)) && all(id.xy<vec2u(s.side-6u)) {
            fur = light(p,i,fur);
        }
        if edge>0.7 && id.y>=1u && id.y+1u<s.side {
            let rim = max(max(seam(p,i-1u),seam(p,i+1u)),max(seam(p,i-s.side),seam(p,i+s.side)));
            fur = mix(fur,s.rim.xyz,rim*select(0.95,0.14,s.coat==MAINE));
        }
        rgb = mix(rgb,fur,coverage);
    }
    // CPU surface bytes are premultiplied before tiny-skia draws decals.
    // Composite the same front / back layers, then return straight RGBA.
    var c = floor(clamp(vec4f(rgb*border,(border+p.shadow*(1.-border))*255.),vec4f(0.),vec4f(255.)))/255.;
    if all(id.xy >= s.decals.xy) && all(id.xy < s.decals.zw) {
        if s.view.w > 0. {
            c += textureLoad(rear,vec2i(id.xy),0)*(1.-c.a);
        }
        let decal = textureLoad(front,vec2i(id.xy),0);
        c = decal+c*(1.-decal.a);
    }
    output[i] = pack4x8unorm(vec4f(c.rgb/max(c.a,1./255.),c.a));
}
