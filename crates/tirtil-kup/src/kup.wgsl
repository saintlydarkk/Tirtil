// Tırtıl — cam küp shader'ı (WGSL).
// Ön yüzler: saydam cam, kenarda kalın cam çerçeve, ışık parlaması, Fresnel kenar ışığı.
// Arka (iç) yüzler: daha koyu, yavaşça kayan renk geçişli iç yansıma.
// Çıktı "önceden çarpılmış alfa" (premultiplied) biçimindedir.

struct Sahne {
    mvp: mat4x4<f32>,
    model: mat4x4<f32>,
    vp: mat4x4<f32>,
    kamera: vec4<f32>,   // xyz: kamera konumu, w: küp ölçeği
    ayar: vec4<f32>,     // x: zaman (sn), y: parlama (0..1), z: gölge yüksekliği, w: genel saydamlık
    renk: vec4<f32>,     // rgb: küpün ana rengi
};

@group(0) @binding(0) var<uniform> s: Sahne;

struct Girdi {
    @location(0) konum: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct Cikti {
    @builtin(position) poz: vec4<f32>,
    @location(0) dunya: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_kup(g: Girdi) -> Cikti {
    var c: Cikti;
    c.poz = s.mvp * vec4<f32>(g.konum, 1.0);
    c.dunya = (s.model * vec4<f32>(g.konum, 1.0)).xyz;
    c.normal = normalize((s.model * vec4<f32>(g.normal, 0.0)).xyz);
    c.uv = g.uv;
    return c;
}

fn renk_gecisi(t: f32) -> vec3<f32> {
    return 0.5 + 0.5 * cos(6.28318 * (vec3<f32>(t) + vec3<f32>(0.0, 0.33, 0.67)));
}

@fragment
fn fs_kup(c: Cikti, @builtin(front_facing) on: bool) -> @location(0) vec4<f32> {
    // Yuvarlatılmış köşeli yüz maskesi
    let q = abs(c.uv - vec2<f32>(0.5)) * 2.0;
    let r = 0.18;
    let kose = length(max(q - vec2<f32>(1.0 - r), vec2<f32>(0.0))) - r;
    if (kose > 0.0) {
        discard;
    }
    let kenar = 1.0 - max(q.x, q.y);              // 0: kenarda, 1: merkezde
    let cerceve = 1.0 - smoothstep(0.07, 0.17, kenar);
    let ince = 1.0 - smoothstep(0.0, 0.03, abs(kenar - 0.045));

    let n = normalize(c.normal);
    let v = normalize(s.kamera.xyz - c.dunya);
    let ndv = abs(dot(n, v));
    let fresnel = pow(1.0 - ndv, 3.0);
    let isik = normalize(vec3<f32>(-0.45, 0.75, 0.6));
    let h = normalize(isik + v);
    let parilti = pow(max(dot(n, h), 0.0), 70.0);
    let zaman = s.ayar.x;
    let parlama = s.ayar.y;
    let taban = s.renk.rgb;

    var renk: vec3<f32>;
    var a: f32;
    if (on) {
        let irid = renk_gecisi(c.uv.x * 0.5 + c.uv.y * 0.35 + ndv * 0.6 + zaman * 0.04);
        renk = mix(taban, irid, 0.14)
             + fresnel * vec3<f32>(0.75, 0.7, 1.0)
             + cerceve * vec3<f32>(0.30, 0.28, 0.55)
             + ince * vec3<f32>(0.65, 0.62, 0.95)
             + parilti * vec3<f32>(1.0, 1.0, 1.0)
             + parlama * 0.25 * vec3<f32>(1.0, 0.85, 0.4);
        a = 0.16 + fresnel * 0.45 + cerceve * 0.42 + ince * 0.35 + parilti + parlama * 0.12;
    } else {
        let irid = renk_gecisi(c.uv.y * 0.9 - c.uv.x * 0.35 + zaman * 0.03);
        renk = mix(taban * 0.35, irid * 0.6, 0.38) + cerceve * vec3<f32>(0.22, 0.2, 0.45);
        a = 0.32 + cerceve * 0.28;
    }
    a = clamp(a * s.ayar.w, 0.0, 1.0);
    return vec4<f32>(min(renk, vec3<f32>(1.0)) * a, a);
}

// ---- Küpün altındaki yumuşak gölge ----

struct GolgeCikti {
    @builtin(position) poz: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_golge(@builtin(vertex_index) i: u32) -> GolgeCikti {
    var koseler = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let p = koseler[i];
    let olcek = s.kamera.w;
    let merkez = s.model[3].xyz;
    let dunya = vec3<f32>(merkez.x + p.x * 1.9 * olcek, s.ayar.z, merkez.z + p.y * 1.9 * olcek);
    var c: GolgeCikti;
    c.poz = s.vp * vec4<f32>(dunya, 1.0);
    c.uv = p;
    return c;
}

@fragment
fn fs_golge(c: GolgeCikti) -> @location(0) vec4<f32> {
    let a = 0.5 * (1.0 - smoothstep(0.1, 1.0, length(c.uv))) * s.ayar.w;
    return vec4<f32>(0.0, 0.0, 0.0, a);
}
