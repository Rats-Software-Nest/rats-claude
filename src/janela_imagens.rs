//! As imagens do modo janela: um pós-processador da ``ratatui-wgpu`` que copia o texto para a
//! janela, como o padrão dela, e cola as imagens do quadro por cima.
//!
//! O app põe as imagens do quadro (``App::quadro_imagens``) com o retângulo de cada uma em
//! células; aqui elas viram pixels. Cada imagem sobe para a GPU já no tamanho em que aparece,
//! reduzida com um filtro bom numa thread de fundo: a redução da GPU na hora de desenhar
//! deixaria o texto de uma captura de tela ilegível. Enquanto a imagem do tamanho certo não fica
//! pronta (ao abrir, ou ao mudar o tamanho da janela), vale a de outro tamanho, se houver, e
//! quando ela fica pronta a thread acorda a janela.

use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use rats_claude::imagens::{QuadroCompartilhado, RefImagem, em_pixels};
use image::RgbaImage;
use ratatui_wgpu::PostProcessor;
use ratatui_wgpu::wgpu::{
    AddressMode, BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingResource,
    BindingType, BlendState, Buffer, BufferBindingType, BufferDescriptor, BufferUsages, Color, ColorTargetState, ColorWrites, CommandEncoder, Device,
    Extent3d, FilterMode, FragmentState, LoadOp, MultisampleState, Operations, Origin3d, PipelineCompilationOptions, PipelineLayoutDescriptor,
    PrimitiveState, PrimitiveTopology, Queue, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor, Sampler,
    SamplerBindingType, SamplerDescriptor, ShaderModule, ShaderStages, StoreOp, SurfaceConfiguration, TexelCopyBufferLayout, TexelCopyTextureInfo,
    Texture, TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor,
    TextureViewDimension, VertexState,
};

/// Quantas texturas ficam na GPU sem aparecer antes de as mais antigas saírem.
const TEXTURAS_GUARDADAS: usize = 48;

/// O que a janela entrega ao pós-processador: o quadro do app e quem acorda a janela quando
/// uma imagem fica pronta.
pub struct Ponte {
    pub quadro: QuadroCompartilhado,
    pub acordar: Arc<dyn Fn() + Send + Sync>,
}

#[repr(C)]
#[derive(bytemuck::Pod, bytemuck::Zeroable, Clone, Copy)]
struct UniformTela {
    tamanho: [f32; 2],
    srgb: u32,
    _folga: u32,
}

#[repr(C)]
#[derive(bytemuck::Pod, bytemuck::Zeroable, Clone, Copy)]
struct UniformRetangulo {
    cantos: [f32; 4],
    srgb: u32,
    _folga: [u32; 3],
}

/// Uma imagem já na GPU, num tamanho.
struct Textura {
    vista: TextureView,
    /// O ``process`` em que ela apareceu por último.
    usada_em: u64,
    _textura: Texture,
}

/// (chave da imagem, largura, altura)
type ChaveTextura = (u64, u32, u32);

/// O que a thread de fundo fez com um pedido.
enum Reducao {
    Pronta(RgbaImage),
    /// A imagem não abriu: não se pede de novo.
    Falhou,
    /// Chegou um pedido mais novo da mesma imagem, e este ficou para trás. Se o tamanho dele
    /// voltar a valer, ele é pedido de novo.
    Descartada,
}

type Reduzida = (ChaveTextura, Reducao);

pub struct PosImagens {
    device: Device,
    quadro: QuadroCompartilhado,
    /// A geração do quadro que foi para a tela por último.
    geracao: u64,

    uniform_tela: Buffer,
    layout: BindGroupLayout,
    amostra_texto: Sampler,
    amostra_imagem: Sampler,
    pipeline_texto: RenderPipeline,
    pipeline_imagem: RenderPipeline,
    grupo_texto: BindGroup,
    /// Um uniform por imagem desenhada no quadro (a mesma imagem pode aparecer duas vezes).
    uniforms_imagem: Vec<Buffer>,

    texturas: HashMap<ChaveTextura, Textura>,
    pedidas: HashSet<ChaveTextura>,
    /// As imagens que não abriram: não se pede de novo.
    falharam: HashSet<u64>,
    trabalho: Sender<(RefImagem, u32, u32)>,
    prontas: Arc<Mutex<Vec<Reduzida>>>,
    processos: u64,
}

fn grupo(device: &Device, layout: &BindGroupLayout, vista: &TextureView, amostra: &Sampler, uniform: &Buffer) -> BindGroup {
    device.create_bind_group(&BindGroupDescriptor {
        label: Some("rtc: grupo"),
        layout,
        entries: &[
            BindGroupEntry { binding: 0, resource: BindingResource::TextureView(vista) },
            BindGroupEntry { binding: 1, resource: BindingResource::Sampler(amostra) },
            BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() },
        ],
    })
}

fn pipeline(device: &Device, layout: &BindGroupLayout, shader: &ShaderModule, formato: TextureFormat, imagem: bool) -> RenderPipeline {
    let disposicao = device.create_pipeline_layout(&PipelineLayoutDescriptor { label: Some("rtc: disposição"), bind_group_layouts: &[Some(layout)], immediate_size: 0 });
    let (vs, fs, blend) = if imagem { ("vs_imagem", "fs_imagem", Some(BlendState::ALPHA_BLENDING)) } else { ("vs_texto", "fs_texto", None) };
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(if imagem { "rtc: imagens" } else { "rtc: texto" }),
        layout: Some(&disposicao),
        vertex: VertexState { module: shader, entry_point: Some(vs), compilation_options: PipelineCompilationOptions::default(), buffers: &[] },
        primitive: PrimitiveState { topology: PrimitiveTopology::TriangleStrip, ..Default::default() },
        depth_stencil: None,
        multisample: MultisampleState::default(),
        fragment: Some(FragmentState {
            module: shader,
            entry_point: Some(fs),
            compilation_options: PipelineCompilationOptions::default(),
            targets: &[Some(ColorTargetState { format: formato, blend, write_mask: ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn amostra(device: &Device, filtro: FilterMode) -> Sampler {
    device.create_sampler(&SamplerDescriptor {
        address_mode_u: AddressMode::ClampToEdge,
        address_mode_v: AddressMode::ClampToEdge,
        address_mode_w: AddressMode::ClampToEdge,
        mag_filter: filtro,
        min_filter: filtro,
        mipmap_filter: ratatui_wgpu::wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

/// A thread que reduz as imagens. Quando várias esperam (a janela mudando de tamanho pede um
/// tamanho novo a cada quadro), só a mais nova de cada imagem é feita.
fn reduzir_em_fundo(fila: Receiver<(RefImagem, u32, u32)>, prontas: Arc<Mutex<Vec<Reduzida>>>, acordar: Arc<dyn Fn() + Send + Sync>) {
    while let Ok(primeiro) = fila.recv() {
        let mut lote = vec![primeiro];
        lote.extend(fila.try_iter());
        let mut ultimos: Vec<(RefImagem, u32, u32)> = Vec::new();
        for t in lote {
            if let Some(i) = ultimos.iter().position(|(img, ..)| img.chave == t.0.chave) {
                let (img, w, h) = ultimos.remove(i);
                prontas.lock().unwrap().push(((img.chave, w, h), Reducao::Descartada));
            }
            ultimos.push(t);
        }
        for (img, w, h) in ultimos {
            let r = img.pixels(w, h).map(Reducao::Pronta).unwrap_or(Reducao::Falhou);
            prontas.lock().unwrap().push(((img.chave, w, h), r));
            acordar();
        }
    }
}

impl PosImagens {
    fn subir(&mut self, queue: &Queue, chave: ChaveTextura, pixels: &RgbaImage) {
        let tamanho = Extent3d { width: pixels.width(), height: pixels.height(), depth_or_array_layers: 1 };
        let textura = self.device.create_texture(&TextureDescriptor {
            label: Some("rtc: imagem"),
            size: tamanho,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            TexelCopyTextureInfo { texture: &textura, mip_level: 0, origin: Origin3d::ZERO, aspect: TextureAspect::All },
            pixels.as_raw(),
            TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * pixels.width()), rows_per_image: Some(pixels.height()) },
            tamanho,
        );
        let vista = textura.create_view(&TextureViewDescriptor::default());
        self.texturas.insert(chave, Textura { vista, usada_em: self.processos, _textura: textura });
    }

    /// Sobe para a GPU as imagens que a thread de fundo acabou de reduzir.
    fn receber_prontas(&mut self, queue: &Queue) {
        let prontas = std::mem::take(&mut *self.prontas.lock().unwrap());
        for (chave, pixels) in prontas {
            self.pedidas.remove(&chave);
            match pixels {
                Reducao::Pronta(p) => self.subir(queue, chave, &p),
                Reducao::Falhou => {
                    self.falharam.insert(chave.0);
                }
                Reducao::Descartada => {}
            }
        }
    }

    /// A textura para desenhar a imagem em ``w``×``h``: a desse tamanho, ou, enquanto ela não
    /// fica pronta, a mais recente de outro tamanho.
    fn textura_para(&mut self, img: &RefImagem, w: u32, h: u32) -> Option<ChaveTextura> {
        let chave = (img.chave, w, h);
        if self.texturas.contains_key(&chave) {
            return Some(chave);
        }
        if !self.pedidas.contains(&chave) && !self.falharam.contains(&img.chave) && self.trabalho.send((img.clone(), w, h)).is_ok() {
            self.pedidas.insert(chave);
        }
        self.texturas.iter().filter(|(k, _)| k.0 == img.chave).max_by_key(|(_, t)| t.usada_em).map(|(k, _)| *k)
    }

    /// As texturas que não aparecem há tempo saem, das mais antigas para as mais novas.
    fn limpar(&mut self) {
        if self.texturas.len() <= TEXTURAS_GUARDADAS {
            return;
        }
        let mut idades: Vec<(u64, ChaveTextura)> = self.texturas.iter().map(|(k, t)| (t.usada_em, *k)).collect();
        idades.sort();
        for (_, k) in idades.into_iter().take(self.texturas.len() - TEXTURAS_GUARDADAS) {
            self.texturas.remove(&k);
        }
    }
}

impl PostProcessor for PosImagens {
    type UserData = Ponte;

    fn compile(device: &Device, text_view: &TextureView, surface_config: &SurfaceConfiguration, ponte: Ponte) -> Self {
        let shader = device.create_shader_module(ratatui_wgpu::wgpu::include_wgsl!("janela_imagens.wgsl"));
        let entrada = |binding, ty| BindGroupLayoutEntry { binding, visibility: ShaderStages::VERTEX_FRAGMENT, ty, count: None };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("rtc: layout"),
            entries: &[
                entrada(
                    0,
                    BindingType::Texture { sample_type: TextureSampleType::Float { filterable: true }, view_dimension: TextureViewDimension::D2, multisampled: false },
                ),
                entrada(1, BindingType::Sampler(SamplerBindingType::Filtering)),
                entrada(2, BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let uniform_tela = device.create_buffer(&BufferDescriptor {
            label: Some("rtc: tela"),
            size: size_of::<UniformTela>() as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        // O texto vai célula por célula (sem borrar as letras); as imagens, que já chegam no
        // tamanho certo, com o linear só para o tempo em que vale a de outro tamanho.
        let amostra_texto = amostra(device, FilterMode::Nearest);
        let amostra_imagem = amostra(device, FilterMode::Linear);
        let grupo_texto = grupo(device, &layout, text_view, &amostra_texto, &uniform_tela);
        let (tx, rx) = channel();
        let prontas: Arc<Mutex<Vec<Reduzida>>> = Arc::default();
        let (p, acordar) = (prontas.clone(), ponte.acordar.clone());
        std::thread::Builder::new().name("rtc-imagens".into()).spawn(move || reduzir_em_fundo(rx, p, acordar)).expect("thread das imagens");
        Self {
            device: device.clone(),
            quadro: ponte.quadro,
            geracao: u64::MAX,
            pipeline_texto: pipeline(device, &layout, &shader, surface_config.format, false),
            pipeline_imagem: pipeline(device, &layout, &shader, surface_config.format, true),
            uniform_tela,
            layout,
            amostra_texto,
            amostra_imagem,
            grupo_texto,
            uniforms_imagem: Vec::new(),
            texturas: HashMap::new(),
            pedidas: HashSet::new(),
            falharam: HashSet::new(),
            trabalho: tx,
            prontas,
            processos: 0,
        }
    }

    fn resize(&mut self, device: &Device, text_view: &TextureView, _surface_config: &SurfaceConfiguration) {
        self.grupo_texto = grupo(device, &self.layout, text_view, &self.amostra_texto, &self.uniform_tela);
    }

    fn process(&mut self, encoder: &mut CommandEncoder, queue: &Queue, _text_view: &TextureView, surface_config: &SurfaceConfiguration, surface_view: &TextureView) {
        self.processos += 1;
        self.receber_prontas(queue);
        let srgb = u32::from(surface_config.format.is_srgb());
        let (sw, sh) = (surface_config.width, surface_config.height);
        queue.write_buffer(&self.uniform_tela, 0, bytemuck::bytes_of(&UniformTela { tamanho: [sw as f32, sh as f32], srgb, _folga: 0 }));

        let quadro = self.quadro.lock().map(|q| q.clone()).unwrap_or_default();
        self.geracao = quadro.geracao;
        // Cada imagem: a textura, os cantos na tela da GPU e a tesoura.
        let mut desenhos = Vec::new();
        for im in &quadro.imagens {
            let Some(px) = em_pixels(im, (quadro.colunas, quadro.linhas), (sw, sh)) else { continue };
            let Some(chave) = self.textura_para(&im.imagem, px.largura, px.altura) else { continue };
            let (x0, y0) = (px.x as f32 / sw as f32 * 2.0 - 1.0, 1.0 - px.y as f32 / sh as f32 * 2.0);
            let (x1, y1) = ((px.x + px.largura as i32) as f32 / sw as f32 * 2.0 - 1.0, 1.0 - (px.y + px.altura as i32) as f32 / sh as f32 * 2.0);
            desenhos.push((chave, [x0, y0, x1, y1], px.tesoura));
        }
        while self.uniforms_imagem.len() < desenhos.len() {
            self.uniforms_imagem.push(self.device.create_buffer(&BufferDescriptor {
                label: Some("rtc: retângulo"),
                size: size_of::<UniformRetangulo>() as u64,
                usage: BufferUsages::COPY_DST | BufferUsages::UNIFORM,
                mapped_at_creation: false,
            }));
        }
        let mut grupos = Vec::with_capacity(desenhos.len());
        for (k, (chave, cantos, tesoura)) in desenhos.iter().enumerate() {
            let Some(t) = self.texturas.get_mut(chave) else { continue };
            t.usada_em = self.processos;
            queue.write_buffer(&self.uniforms_imagem[k], 0, bytemuck::bytes_of(&UniformRetangulo { cantos: *cantos, srgb, _folga: [0; 3] }));
            grupos.push((grupo(&self.device, &self.layout, &t.vista, &self.amostra_imagem, &self.uniforms_imagem[k]), *tesoura));
        }

        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("rtc: tela"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: surface_view,
                resolve_target: None,
                ops: Operations { load: LoadOp::Clear(Color::TRANSPARENT), store: StoreOp::Store },
                depth_slice: None,
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline_texto);
        pass.set_bind_group(0, &self.grupo_texto, &[]);
        pass.draw(0..3, 0..1);
        pass.set_pipeline(&self.pipeline_imagem);
        for (g, (x, y, w, h)) in &grupos {
            pass.set_scissor_rect(*x, *y, *w, *h);
            pass.set_bind_group(0, g, &[]);
            pass.draw(0..4, 0..1);
        }
        drop(pass);
        self.limpar();
    }

    /// A tela se refaz quando o quadro trocou de imagens ou uma imagem ficou pronta, mesmo sem
    /// o texto mudar.
    fn needs_update(&self) -> bool {
        let geracao = self.quadro.lock().map(|q| q.geracao).unwrap_or(self.geracao);
        geracao != self.geracao || !self.prontas.lock().map(|p| p.is_empty()).unwrap_or(true)
    }
}

#[cfg(test)]
mod testes {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use rats_claude::imagens::{ImagemTela, NaTela};
    use ratatui_wgpu::wgpu::{
        self, CommandEncoderDescriptor, CompositeAlphaMode, MapMode, PresentMode, TexelCopyBufferInfo, wgt::PollType,
    };

    use super::*;

    const LADO: u32 = 100;

    /// Um dispositivo da GPU sem janela. Sem nenhum (uma máquina sem Vulkan nem GL, nem o
    /// lavapipe), o teste não tem como rodar e passa.
    fn dispositivo() -> Option<(Device, Queue)> {
        let instancia = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adaptador = futures::executor::block_on(instancia.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        futures::executor::block_on(adaptador.request_device(&wgpu::DeviceDescriptor::default())).ok()
    }

    fn textura(device: &Device, uso: TextureUsages) -> Texture {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d { width: LADO, height: LADO, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: uso,
            view_formats: &[],
        })
    }

    /// Os pixels da textura, lidos de volta da GPU.
    fn ler(device: &Device, queue: &Queue, t: &Texture) -> RgbaImage {
        let por_linha = 256 * (4 * LADO).div_ceil(256);
        let buffer = device.create_buffer(&BufferDescriptor { label: None, size: (por_linha * LADO) as u64, usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            t.as_image_copy(),
            TexelCopyBufferInfo { buffer: &buffer, layout: TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(por_linha), rows_per_image: Some(LADO) } },
            Extent3d { width: LADO, height: LADO, depth_or_array_layers: 1 },
        );
        queue.submit(Some(encoder.finish()));
        buffer.slice(..).map_async(MapMode::Read, |_| {});
        device.poll(PollType::wait_indefinitely()).unwrap();
        let dados = buffer.slice(..).get_mapped_range().unwrap();
        let mut img = RgbaImage::new(LADO, LADO);
        for y in 0..LADO {
            let linha = &dados[(y * por_linha) as usize..(y * por_linha + 4 * LADO) as usize];
            for x in 0..LADO {
                let i = (4 * x) as usize;
                img.put_pixel(x, y, image::Rgba([linha[i], linha[i + 1], linha[i + 2], linha[i + 3]]));
            }
        }
        img
    }

    /// Três pedidos da mesma imagem na fila: só o mais novo é reduzido, e os outros voltam como
    /// descartados, para o tamanho deles poder ser pedido de novo.
    #[test]
    fn so_o_pedido_mais_novo_de_cada_imagem() {
        let mut png = std::io::Cursor::new(Vec::new());
        RgbaImage::new(8, 8).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let img = ImagemTela::de_bytes(png.into_inner()).unwrap();
        let (tx, rx) = channel();
        for w in [2, 3, 4] {
            tx.send((img.clone(), w, w)).unwrap();
        }
        drop(tx);
        let prontas: Arc<Mutex<Vec<Reduzida>>> = Arc::default();
        reduzir_em_fundo(rx, prontas.clone(), Arc::new(|| {}));
        let r = prontas.lock().unwrap();
        let resumo: Vec<(u32, &str)> = r
            .iter()
            .map(|((_, w, _), x)| (*w, match x { Reducao::Pronta(_) => "pronta", Reducao::Falhou => "falhou", Reducao::Descartada => "descartada" }))
            .collect();
        assert_eq!(resumo, vec![(2, "descartada"), (3, "descartada"), (4, "pronta")]);
    }

    /// Uma grade de 10×5 células em 100×100 px (células de 10×20) com o texto todo num cinza, e
    /// uma imagem vermelha de 40×40 px na coluna 2 e na linha 1. Ela aparece depois que a thread
    /// a reduz (e acorda a janela); com só a primeira linha da reserva inteira, a segunda fica com
    /// o texto.
    #[test]
    fn cola_a_imagem_por_cima_do_texto() {
        let Some((device, queue)) = dispositivo() else {
            eprintln!("sem GPU: o teste do pós-processador não roda");
            return;
        };
        let texto = textura(&device, TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST);
        let cinza = RgbaImage::from_pixel(LADO, LADO, image::Rgba([40, 42, 54, 255]));
        queue.write_texture(
            texto.as_image_copy(),
            cinza.as_raw(),
            TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * LADO), rows_per_image: Some(LADO) },
            Extent3d { width: LADO, height: LADO, depth_or_array_layers: 1 },
        );
        let destino = textura(&device, TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC);
        let config = SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT,
            format: TextureFormat::Rgba8Unorm,
            width: LADO,
            height: LADO,
            present_mode: PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: CompositeAlphaMode::Auto,
            color_space: wgpu::SurfaceColorSpace::Auto,
            view_formats: vec![],
        };

        let mut png = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(40, 40, image::Rgba([255, 0, 0, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let vermelha = ImagemTela::de_bytes(png.into_inner()).unwrap();
        let quadro: QuadroCompartilhado = Arc::default();
        let na_tela = NaTela { imagem: vermelha, x: 2, y: 1, colunas: 6, linhas: 2, visivel: (2, 1, 6, 2) };
        quadro.lock().unwrap().trocar(vec![na_tela.clone()], 10, 5);
        let acordou = Arc::new(AtomicUsize::new(0));
        let a = acordou.clone();
        let ponte = Ponte { quadro: quadro.clone(), acordar: Arc::new(move || _ = a.fetch_add(1, Ordering::SeqCst)) };

        let vista_texto = texto.create_view(&TextureViewDescriptor::default());
        let vista_destino = destino.create_view(&TextureViewDescriptor::default());
        let mut pos = PosImagens::compile(&device, &vista_texto, &config, ponte);
        let processar = |pos: &mut PosImagens| {
            let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
            pos.process(&mut encoder, &queue, &vista_texto, &config, &vista_destino);
            queue.submit(Some(encoder.finish()));
            ler(&device, &queue, &destino)
        };
        assert!(pos.needs_update());
        // A primeira vez só pede a imagem: sai o texto.
        let antes = processar(&mut pos);
        assert_eq!(antes.get_pixel(30, 30).0, [40, 42, 54, 255]);
        assert!(!pos.needs_update() || acordou.load(Ordering::SeqCst) > 0);
        let limite = Instant::now() + Duration::from_secs(10);
        while acordou.load(Ordering::SeqCst) == 0 && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(pos.needs_update(), "a imagem pronta pede outro quadro");
        let depois = processar(&mut pos);
        assert_eq!(depois.get_pixel(30, 30).0, [255, 0, 0, 255]);
        assert_eq!(depois.get_pixel(59, 59).0, [255, 0, 0, 255]);
        assert_eq!(depois.get_pixel(60, 30).0, [40, 42, 54, 255]);
        assert_eq!(depois.get_pixel(30, 61).0, [40, 42, 54, 255]);
        assert!(!pos.needs_update());

        // Só a primeira linha da reserva inteira: a imagem para no fim dela.
        quadro.lock().unwrap().trocar(vec![NaTela { visivel: (2, 1, 6, 1), ..na_tela }], 10, 5);
        assert!(pos.needs_update());
        let cortada = processar(&mut pos);
        assert_eq!(cortada.get_pixel(30, 30).0, [255, 0, 0, 255]);
        assert_eq!(cortada.get_pixel(30, 45).0, [40, 42, 54, 255]);
    }
}
