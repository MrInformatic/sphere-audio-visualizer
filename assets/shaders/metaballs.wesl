import package::filmic::filmic;

struct Sphere {
    position: vec2<f32>,
    radius: f32,
};

struct Args { 
    color: vec3<f32>,
    size: vec2<f32>,
    zoom: f32,
};

@group(0) @binding(0)
var<storage, read> args: Args;

struct Spheres {
    spheres: array<Sphere>,
};

@group(0) @binding(1)
var<storage, read> spheres: Spheres;

// `filmic` desaturates a pure hue from a radiance of about 10 on and turns it white at about 300.
// The bloom stays below that range and the balls are above it, which gives them a hard edge.
const BLOOM_RADIANCE: f32 = 1.5;
const MAX_BLOOM_RADIANCE: f32 = 8.0;
// How fast the bloom fades with the distance to a ball. Lower values light up the whole background.
const BLOOM_FALLOFF: f32 = 3.0;
const BALL_RADIANCE: f32 = 400.0;
// How fast the field of a ball falls off. Higher values separate the balls, lower values merge them.
const BALL_FALLOFF: f32 = 2.5;
// The width of the edge in pixels
const EDGE_WIDTH: f32 = 2.0;

@vertex
fn vertex(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
    let x = f32(vertex_index & 1u) * 2.0 - 1.0;
    let y = f32(vertex_index & 2u) - 1.0;

    let position = vec4<f32>(x, y, 0.0, 1.0);

    return position;
}

@fragment
fn fragment(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var bloom = 0.0;
    var field = 0.0;

    // The width of the viewport is fixed, so that the balls are round for every aspect ratio
    let position = (pos.xy * 2.0 - args.size) / args.size.x * args.zoom;

    let count = arrayLength(&spheres.spheres);
    for(var i: u32 = 0u; i < count; i = i + 1u) {
        let oc = position - spheres.spheres[i].position;
        let proximity = spheres.spheres[i].radius * inverseSqrt(max(dot(oc, oc), 1e-6));

        bloom = bloom + pow(proximity, BLOOM_FALLOFF);
        field = field + pow(proximity, BALL_FALLOFF);
    }

    // The distance to the center relative to the radius for a single ball, the edge is at 1.0
    let ball_distance = pow(max(field, 1e-12), -1.0 / BALL_FALLOFF);
    let edge_distance = (1.0 - ball_distance) / max(fwidth(ball_distance), 1e-6);
    let coverage = smoothstep(-0.5, 0.5, edge_distance / EDGE_WIDTH);

    let unlimited_bloom = bloom * BLOOM_RADIANCE;
    let bloom_radiance = max(unlimited_bloom / (1.0 + unlimited_bloom / MAX_BLOOM_RADIANCE), 1e-6);
    // Interpolated logarithmically like `filmic` works, otherwise almost the whole edge would be white
    let radiance = args.color * bloom_radiance * pow(BALL_RADIANCE / bloom_radiance, coverage);

    return filmic(vec4<f32>(radiance, 1.0));
}
