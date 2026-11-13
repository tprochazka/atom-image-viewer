@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> radius: vec4<f32>;
struct Vertex { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn vs(@builtin(vertex_index) index: u32) -> Vertex {
    let x=f32((index << 1u) & 2u);
    let y=f32(index & 2u);
    var out:Vertex;
    out.uv=vec2<f32>(x,y);
    out.position=vec4<f32>(x*2.0-1.0,1.0-y*2.0,0.0,1.0);
    return out;
}
fn blur(uv:vec2<f32>,direction:vec2<f32>)->vec4<f32> {
    var result=vec4<f32>(0.0);var total=0.0;
    let step=direction*radius.xy/vec2<f32>(textureDimensions(source));
    for(var i:i32=-12;i<=12;i=i+1) {
        let weight=exp(-f32(i*i)/50.0);
        result+=textureSampleLevel(source,linear_sampler,uv+f32(i)*step,0.0)*weight;
        total+=weight;
    }
    return result/total;
}
@fragment fn horizontal(in:Vertex)->@location(0) vec4<f32> {return blur(in.uv,vec2<f32>(1.0,0.0));}
@fragment fn vertical(in:Vertex)->@location(0) vec4<f32> {return blur(in.uv,vec2<f32>(0.0,1.0));}
