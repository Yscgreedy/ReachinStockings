//! Offscreen planar #100 diagnostic. No window, tonemap or synthetic GPU fallback.
use reachin_textile::optics::opacity_v1;
use serde::Deserialize;
use serde_json::json;
use wgpu::{self as w, util::DeviceExt};

#[derive(Deserialize)]
struct Sweep {
    fixture: String,
    rows: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    id: String,
    rgb: [u8; 3],
    v_axis: bool,
    view: f32,
    light: f32,
    layers: u8,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sweep: Sweep = serde_json::from_reader(std::io::stdin())?;
    if sweep.rows.len() != 138 {
        return Err("expected 138 planar cases".into());
    }
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let info = adapter.get_info();
    if !matches!(
        info.device_type,
        w::DeviceType::DiscreteGpu | w::DeviceType::IntegratedGpu
    ) {
        return Err("physical GPU required".into());
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let shader = device.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("Studio grazing"),
        source: w::ShaderSource::Wgsl(
            concat!(
                include_str!("../src/shaders/stocking.wgsl"),
                "\n",
                include_str!("grazing.wgsl")
            )
            .into(),
        ),
    });
    let format = w::TextureFormat::Rgba16Float;
    let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: w::VertexState {
            module: &shader,
            entry_point: Some("plate_vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: Some("plate_fs"),
            compilation_options: Default::default(),
            targets: &[Some(w::ColorTargetState {
                format,
                blend: Some(w::BlendState::ALPHA_BLENDING),
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let input: Vec<_> = sweep
        .rows
        .iter()
        .map(|case| {
            let [r, g, b] = case.rgb.map(|v| f32::from(v) / 255.);
            let (s, c) = case.view.to_radians().sin_cos();
            let (x, y) = if case.v_axis { (0., s) } else { (s, 0.) };
            [
                r,
                g,
                b,
                f32::from(case.layers),
                x,
                y,
                c,
                case.light.to_radians().sin(),
            ]
        })
        .collect();
    let rays = device.create_buffer_init(&w::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&input),
        usage: w::BufferUsages::STORAGE,
    });
    let group = device.create_bind_group(&w::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[w::BindGroupEntry {
            binding: 5,
            resource: rays.as_entire_binding(),
        }],
    });
    let size = w::Extent3d {
        width: 10,
        height: input.len() as u32,
        depth_or_array_layers: 1,
    };
    let image = device.create_texture(&w::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = image.create_view(&Default::default());
    let read = device.create_buffer(&w::BufferDescriptor {
        label: None,
        size: 256 * input.len() as u64,
        usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::BLACK),
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..3);
    }
    encoder.copy_texture_to_buffer(
        image.as_image_copy(),
        w::TexelCopyBufferInfo {
            buffer: &read,
            layout: w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: Some(size.height),
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    let slice = read.slice(..);
    slice.map_async(w::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(w::PollType::Wait {
        submission_index: None,
        timeout: Some(std::time::Duration::from_secs(60)),
    })?;
    rx.recv()??;
    let mapped = slice.get_mapped_range()?;
    let mut rows = serde_json::Map::new();
    for (case, row) in sweep.rows.iter().zip(mapped.chunks_exact(256)) {
        let read_rgb = |col: usize| -> [f32; 3] {
            let i = 8 * (col + if case.v_axis { 5 } else { 0 });
            std::array::from_fn(|ch| {
                half::f16::from_le_bytes([row[i + 2 * ch], row[i + 2 * ch + 1]]).to_f32()
            })
        };
        let mu = case.view.to_radians().cos();
        let alpha = opacity_v1(
            Some(case.rgb.map(|v| f32::from(v) / 255.)),
            55. / 255.,
            mu,
            1.05,
        );
        let cpu = (1. - alpha).powi(i32::from(case.layers));
        let black = read_rgb(2);
        let white = read_rgb(3);
        if !(0..3).all(|ch| (white[ch] - black[ch] - cpu).abs() < 0.003) {
            return Err(format!("{}: {black:?} {white:?} vs {cpu}", case.id).into());
        }
        rows.insert(case.id.clone(),json!({"bare_black":read_rgb(0),"bare_white":read_rgb(1),"black":black,"white":white,"gray":read_rgb(4),"cpu_gain":cpu,"glossy_direct_black":black}));
    }
    println!(
        "{}",
        json!({"fixture":sweep.fixture,"host":"studio_wgpu_plate","space":"linear_rec709","adapter":info.name,"backend":format!("{:?}",info.backend),"rows":rows})
    );
    Ok(())
}
