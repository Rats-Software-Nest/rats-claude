// O texto e as imagens do modo janela (src/janela_imagens.rs).
//
// O texto é o mesmo blit do pós-processador padrão da ratatui-wgpu: a grade de células esticada
// até a janela. As imagens vão por cima, cada uma num retângulo da tela, já no tamanho em pixels
// em que aparecem. As duas texturas guardam as cores em sRGB: numa superfície sRGB, o shader as
// leva para o linear (a potência 2,2, como a ratatui-wgpu faz com o texto).

struct Tela {
    tamanho: vec2<f32>,
    srgb: u32,
    _folga: u32,
}

@group(0) @binding(0) var texto: texture_2d<f32>;
@group(0) @binding(1) var amostra_texto: sampler;
@group(0) @binding(2) var<uniform> tela: Tela;

// Um triângulo que cobre a tela inteira.
@vertex
fn vs_texto(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let v = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(v * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn fs_texto(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / tela.tamanho;
    let fator = select(1.0, 2.2, tela.srgb != 0u);
    let cor = pow(textureSample(texto, amostra_texto, uv), vec4(vec3(fator), 1.0));
    return select(cor, vec4(0.0), uv.x > 1.0 || uv.y > 1.0);
}

struct Retangulo {
    // Os cantos de cima à esquerda (xy) e de baixo à direita (zw), nas coordenadas da tela da GPU.
    cantos: vec4<f32>,
    srgb: u32,
    _folga0: u32,
    _folga1: u32,
    _folga2: u32,
}

@group(0) @binding(0) var imagem: texture_2d<f32>;
@group(0) @binding(1) var amostra_imagem: sampler;
@group(0) @binding(2) var<uniform> ret: Retangulo;

struct Ponto {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// Quatro vértices em tira: os cantos do retângulo.
@vertex
fn vs_imagem(@builtin(vertex_index) i: u32) -> Ponto {
    let c = vec2(f32(i & 1u), f32((i >> 1u) & 1u));
    return Ponto(vec4(mix(ret.cantos.xy, ret.cantos.zw, c), 0.0, 1.0), c);
}

@fragment
fn fs_imagem(p: Ponto) -> @location(0) vec4<f32> {
    let fator = select(1.0, 2.2, ret.srgb != 0u);
    let cor = textureSample(imagem, amostra_imagem, p.uv);
    return vec4(pow(cor.rgb, vec3(fator)), cor.a);
}
