// Tırtıl — cam küp shader'ı (WGSL).
// Küp, kenarları yuvarlatılmış kapalı bir gövdedir (tek parça, boşluksuz).
// Görünüm: koyu dumanlı kalın cam; içinde yumuşak, renkli, bulanık ışık alanları
// (dünya uzayında sabit bir "ortam" — küp döndükçe renkler kayar), her yüzde
// kalın cam çerçeve ve ince parlak kenar çizgileri.
// Çıktı "önceden çarpılmış alfa" (premultiplied), değerler ekran (sRGB) uzayındadır.

struct Sahne {
    mvp: mat4x4<f32>,
    model: mat4x4<f32>,
    vp: mat4x4<f32>,
    kamera: vec4<f32>,   // xyz: kamera konumu, w: küp ölçeği
    ayar: vec4<f32>,     // x: zaman (sn), y: parlama (0..1), z: gölge yüksekliği, w: genel saydamlık
    renk: vec4<f32>,     // rgb: küpün ana rengi (iç ışığa hafif ton verir)
    etiket: vec4<f32>,   // x: vurgulu kenar (-1 yok), y: kenar yazılarının görünürlüğü
};

@group(0) @binding(0) var<uniform> s: Sahne;
@group(0) @binding(1) var etiket_doku: texture_2d<f32>;
@group(0) @binding(2) var ornekleyici: sampler;

struct Girdi {
    @location(0) konum: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct Cikti {
    @builtin(position) poz: vec4<f32>,
    @location(0) dunya: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) yerel: vec3<f32>,
};

@vertex
fn vs_kup(g: Girdi) -> Cikti {
    var c: Cikti;
    c.poz = s.mvp * vec4<f32>(g.konum, 1.0);
    c.dunya = (s.model * vec4<f32>(g.konum, 1.0)).xyz;
    c.normal = normalize((s.model * vec4<f32>(g.normal, 0.0)).xyz);
    c.yerel = g.konum;
    return c;
}

// ---- Matcap gölgelendirme ----
// Yüzey normalinin ekrana göre yönü (görüş uzayı normali) bir "ışık küresi" üzerinde
// bir nokta seçer; renk o noktadan okunur. Gerçek kırılma hesabı yoktur; görünümü
// modelin pahlı geometrisi verir: her eğim küre üzerinde başka bir renge denk gelir.
// Küre burada dokudan değil, doğrudan formülden üretilir (Tırtıl'ın kendi tasarımı).

fn yumusak(p: vec2<f32>, m: vec2<f32>, gen: f32) -> f32 {
    let d = p - m;
    return exp(-dot(d, d) / (gen * gen));
}

// Gri ton ortam: koyu merkez, parlak kenar halkası, üst-solda yumuşak ışık.
fn ortam_gri(p: vec2<f32>) -> f32 {
    let r = length(p);
    var e = 0.10 + 0.14 * smoothstep(0.55, 1.0, r);                 // kenara doğru aydınlanma
    e += 0.85 * smoothstep(0.955, 0.985, r) * (1.0 - smoothstep(0.995, 1.0, r)); // ince parlak halka (yalnız sıyıran açılar)
    e += 0.45 * yumusak(p, vec2<f32>(-0.45, 0.55), 0.22);           // tepe ışığı
    e += 0.18 * yumusak(p, vec2<f32>(0.5, -0.5), 0.35);
    return clamp(e, 0.0, 1.0);
}

// Renk alanı: küre üzerinde yavaşça kayan camgöbeği / zeytin / mavi / mor bölgeler.
fn ortam_renk(p: vec2<f32>, t: f32) -> vec3<f32> {
    let kay = vec2<f32>(sin(t * 0.21), cos(t * 0.17)) * 0.08;
    var c = vec3<f32>(0.16, 0.18, 0.24) * 0.6;
    c += vec3<f32>(0.22, 0.66, 0.58) * yumusak(p + kay, vec2<f32>(-0.50, 0.42), 0.60);  // camgöbeği
    c += vec3<f32>(0.50, 0.58, 0.22) * yumusak(p - kay, vec2<f32>(-0.62, -0.50), 0.38); // zeytin
    c += vec3<f32>(0.22, 0.30, 0.80) * yumusak(p + kay, vec2<f32>(0.58, -0.15), 0.48);  // mavi
    c += vec3<f32>(0.48, 0.30, 0.68) * yumusak(p - kay, vec2<f32>(0.15, -0.68), 0.42);  // mor
    c += vec3<f32>(0.40, 0.44, 0.48) * yumusak(p, vec2<f32>(0.15, 0.62), 0.35);         // gri üst
    return c;
}

fn matcap(n: vec3<f32>, kayma: vec2<f32>, t: f32) -> vec3<f32> {
    // Normal + küp içindeki konuma bağlı küçük kayma: düz yüzler de tek renk kalmaz,
    // kalın camın içinden bakılıyormuş gibi yüz boyunca renk akar.
    let p = n.xy * 0.98 + kayma;
    let e = ortam_gri(n.xy * 0.98) * 0.75 + ortam_gri(p * 0.55) * 0.25;
    let renk = ortam_renk(p, t);
    // GameCube tarzı tek aşamalı karışım: koyu renk ile parlak renk arası, iki kat parlatılmış.
    let koyu = renk * 0.26;
    let acik = mix(renk, vec3<f32>(0.85, 0.88, 0.95), 0.40 * smoothstep(0.93, 0.99, length(n.xy)) + 0.22) * 0.62;
    // Yuvarlak dış kenarda ince gökkuşağı kırılması (kalın camın renk ayrıştırması).
    let r = length(n.xy);
    let halka = smoothstep(0.94, 0.975, r) * (1.0 - smoothstep(0.995, 1.0, r));
    let irid = 0.5 + 0.5 * cos(6.28318 * (vec3<f32>(r * 4.0 + n.x * 0.7) + vec3<f32>(0.0, 0.33, 0.67)));
    return clamp(mix(koyu, acik, e) * 2.0 + irid * halka * 0.22, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_kup(c: Cikti, @builtin(front_facing) on: bool) -> @location(0) vec4<f32> {
    var n = normalize(c.normal);
    let zaman = s.ayar.x;
    let merkez = s.model[3].xyz;
    let yerel_ekran = (c.dunya.xy - merkez.xy) / max(s.kamera.w, 0.001);
    let kayma = yerel_ekran * 0.42;
    let parlama = s.ayar.y;
    var renk: vec3<f32>;
    var a: f32;
    if (on) {
        renk = matcap(n, kayma, zaman);
        let kenar = smoothstep(0.55, 1.0, length(n.xy)); // yana bakan yüzeyler daha opak
        a = 0.62 + 0.30 * kenar;
        renk += parlama * 0.15 * vec3<f32>(0.9, 0.8, 0.45);
        // Ön yüzün (+Z) kenar yazıları: yüzeye basılı, küple birlikte döner.
        if (s.etiket.y > 0.001 && c.yerel.z > 0.9) {
            let uv = vec2<f32>(c.yerel.x * 0.5 + 0.5, 0.5 - c.yerel.y * 0.5);
            let t = textureSampleLevel(etiket_doku, ornekleyici, uv, 0.0);
            let sira = round(t.b * 255.0 / 60.0) - 1.0;
            var yazi_rengi = vec3<f32>(0.95, 0.96, 0.98);
            if (s.etiket.x >= 0.0 && abs(sira - s.etiket.x) < 0.5) {
                yazi_rengi = vec3<f32>(1.0, 0.86, 0.36);
            }
            let g = t.g * 0.55 * s.etiket.y;
            let y = t.r * s.etiket.y;
            renk = mix(renk, vec3<f32>(0.0), g);
            a = max(a, g * 0.8);
            renk = mix(renk, yazi_rengi, y);
            a = max(a, y);
        }
    } else {
        // Arka (iç) yüzler: normali izleyiciye çevir, koyu ve soluk göster.
        n = -n;
        renk = matcap(n, -kayma * 0.8, zaman + 3.0) * 0.6;
        a = 0.55;
    }
    a = clamp(a * s.ayar.w, 0.0, 1.0);
    return vec4<f32>(renk * a, a);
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
