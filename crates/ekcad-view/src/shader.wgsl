struct Scene { view_proj: mat4x4f, eye: vec4f, right: vec4f, up: vec4f }
@group(0) @binding(0) var<uniform> scene: Scene;

struct In {
    @location(0) p: vec3f,
    @location(1) n: vec3f,
    @location(2) c: vec4f,
    @location(3) m0: vec4f,
    @location(4) m1: vec4f,
    @location(5) m2: vec4f,
    @location(6) m3: vec4f,
    @location(7) tint: vec4f,
    @location(8) look: vec4f,
}
struct Out {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec4f,
    @location(3) stripes: f32,
}

@vertex fn vertex(in: In) -> Out {
    let world = mat4x4f(in.m0, in.m1, in.m2, in.m3) * vec4f(in.p, 1);
    let turn = mat3x3f(in.m0.xyz, in.m1.xyz, in.m2.xyz);
    // Undo the stretch twice, so normals stay square to a stretched surface.
    let size = vec3f(dot(turn[0], turn[0]), dot(turn[1], turn[1]), dot(turn[2], turn[2]));
    let color = pow(mix(in.c.rgb, in.tint.rgb, in.tint.a), vec3f(2.2));
    return Out(scene.view_proj * world, world.xyz, turn * (in.n / size), vec4f(color, min(in.c.a * 1.004, 1.0) * in.look.x), in.look.y);
}

@fragment fn lit(in: Out) -> @location(0) vec4f {
    let view = normalize(scene.eye.xyz - in.world);
    let n = normalize(in.normal);
    // Lights follow the camera, so surface detail reads from every side.
    let key = normalize(view + scene.up.xyz * 0.7 - scene.right.xyz * 0.6);
    let fill = normalize(view + scene.right.xyz * 1.2 - scene.up.xyz * 0.3);
    let diffuse = 0.12 + 0.75 * max(dot(n, key), 0.0) + 0.22 * max(dot(n, fill), 0.0);
    let shine = 0.10 * pow(max(dot(n, normalize(key + view)), 0.0), 40.0);
    // Holes get diagonal stripes.
    let band = step(0.5, fract((in.world.x + in.world.y + in.world.z) / 4.0));
    let dark = 1.0 - 0.35 * band * in.stripes;
    return vec4f(in.color.rgb * diffuse * dark + shine, in.color.a);
}

@fragment fn plain(in: Out) -> @location(0) vec4f { return in.color; }
