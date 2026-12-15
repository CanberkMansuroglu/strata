//! M1 penceresi: 640×360 render target, çoklu-chunk dünya, kamera, dirty upload.

use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::{
    asset::RenderAssetUsages,
    camera::{visibility::RenderLayers, RenderTarget, ScalingMode},
    diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin},
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
    window::{PrimaryWindow, WindowResolution},
};
use sand_core::{
    is_reactant, ChunkUploadKind, MaterialId, PixelWorld, ALL_MATERIALS, CHUNK_SIZE, EMPTY,
    MATERIALS, SAND, STONE, WORLD_CHUNKS_X, WORLD_CHUNKS_Y, WORLD_HEIGHT, WORLD_WIDTH,
};
use sand_sim::{advance_timestep, scenes};
use std::hint::black_box;
use std::time::Instant;

const VIRTUAL_WIDTH: u32 = 640;
const VIRTUAL_HEIGHT: u32 = 360;
const PAINT_RADIUS: i32 = 4;
const BRUSH_MAX: i32 = 16;
/// Eski M1 test sahnesinin tohumu (F5).
const TEST_SCENE_SEED: u64 = 0x5A10;
const CAMERA_SPEED: f32 = 300.0;

const WORLD_LAYER: RenderLayers = RenderLayers::layer(0);
const SCREEN_LAYER: RenderLayers = RenderLayers::layer(1);

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(ImagePlugin::default_nearest())
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "strata".into(),
                        resolution: WindowResolution::new(1280, 720),
                        ..default()
                    }),
                    ..default()
                }),
        )
        .add_plugins(FrameTimeDiagnosticsPlugin::default())
        .insert_resource(SimWorld(PixelWorld::test_scene(TEST_SCENE_SEED)))
        .insert_resource(SimClock { acc: 0.0 })
        .insert_resource(SelectedMaterial(SAND))
        .insert_resource(Sandbox {
            brush: PAINT_RADIUS,
            paused: false,
            scene: None,
            step_once: false,
        })
        .insert_resource(WorldCameraState::default())
        .insert_resource(ChunkTextures::default())
        .insert_resource(FramePhaseTimings::default())
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                camera_move,
                select_material,
                sandbox_controls,
                tick_sim,
                paint_input,
                upload_dirty_chunks,
            )
                .chain(),
        )
        .add_systems(PostUpdate, update_title)
        .run();
}

#[derive(Resource)]
struct SimWorld(PixelWorld);

#[derive(Resource)]
struct SimClock {
    acc: f64,
}

/// CPU faz süreleri (ms). `render/diğer` = kare süresi − sim − upload.
#[derive(Resource, Default)]
struct FramePhaseTimings {
    sim_ms: f64,
    upload_ms: f64,
}

#[derive(Resource, Clone, Copy)]
struct SelectedMaterial(MaterialId);

/// Deney ortamı durumu: fırça, duraklatma, yüklü sahne.
#[derive(Resource)]
struct Sandbox {
    brush: i32,
    paused: bool,
    /// `None` = M1 test sahnesi (F5), `Some(i)` = `scenes::SCENES[i]`.
    scene: Option<usize>,
    /// Duraklatılmışken bir sonraki karede tek tick.
    step_once: bool,
}

/// Materyal tuşları: 1..9, 0, - → `ALL_MATERIALS` sırası; E silgi.
const MATERIAL_KEYS: [KeyCode; 11] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
    KeyCode::Digit0,
    KeyCode::Minus,
];
const SCENE_KEYS: [KeyCode; 4] = [KeyCode::F1, KeyCode::F2, KeyCode::F3, KeyCode::F4];

/// Dünya koordinatında kamera merkezi. Kesir kısım upsample ofseti.
#[derive(Resource)]
struct WorldCameraState {
    position: Vec2,
}

impl Default for WorldCameraState {
    fn default() -> Self {
        Self {
            position: Vec2::new(WORLD_WIDTH as f32 * 0.5, WORLD_HEIGHT as f32 * 0.35),
        }
    }
}

#[derive(Resource, Default)]
struct ChunkTextures {
    handles: Vec<Handle<Image>>,
    /// Chunk başına son yüklenen dirty_gen.
    last_dirty_gen: Vec<u32>,
    /// Önceki karede görünür müydü — girişte tam blit (S1.1).
    was_visible: Vec<bool>,
}

#[derive(Component)]
struct WorldCamera;

#[derive(Component)]
struct ScreenCamera;

#[derive(Component)]
struct VirtualCanvas;

#[derive(Component)]
struct ChunkSprite;

fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut chunk_textures: ResMut<ChunkTextures>,
) {
    let mut handles = Vec::with_capacity(WORLD_CHUNKS_X * WORLD_CHUNKS_Y);
    for _ in 0..(WORLD_CHUNKS_X * WORLD_CHUNKS_Y) {
        handles.push(images.add(make_cpu_texture(CHUNK_SIZE as u32, CHUNK_SIZE as u32)));
    }
    chunk_textures.handles = handles;
    chunk_textures.last_dirty_gen = vec![0; WORLD_CHUNKS_X * WORLD_CHUNKS_Y];
    chunk_textures.was_visible = vec![false; WORLD_CHUNKS_X * WORLD_CHUNKS_Y];

    let canvas = make_render_target(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
    let canvas_handle = images.add(canvas);

    commands.spawn((
        Camera2d,
        Camera {
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.07, 0.08, 0.10)),
            ..default()
        },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: VIRTUAL_WIDTH as f32,
                height: VIRTUAL_HEIGHT as f32,
            },
            ..OrthographicProjection::default_2d()
        }),
        RenderTarget::Image(canvas_handle.clone().into()),
        Msaa::Off,
        WorldCamera,
        WORLD_LAYER,
    ));

    for cy in 0..WORLD_CHUNKS_Y {
        for cx in 0..WORLD_CHUNKS_X {
            let idx = cy * WORLD_CHUNKS_X + cx;
            let center_x = cx as f32 * CHUNK_SIZE as f32 + CHUNK_SIZE as f32 * 0.5;
            let center_y = cy as f32 * CHUNK_SIZE as f32 + CHUNK_SIZE as f32 * 0.5;
            commands.spawn((
                Sprite::from_image(chunk_textures.handles[idx].clone()),
                Transform::from_xyz(center_x, center_y, 0.0),
                ChunkSprite,
                WORLD_LAYER,
            ));
        }
    }

    commands.spawn((
        Camera2d,
        Camera {
            order: 0,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.02, 0.02, 0.025)),
            ..default()
        },
        Projection::Orthographic(OrthographicProjection {
            ..OrthographicProjection::default_2d()
        }),
        Msaa::Off,
        ScreenCamera,
        SCREEN_LAYER,
    ));

    commands.spawn((
        Sprite::from_image(canvas_handle),
        VirtualCanvas,
        SCREEN_LAYER,
    ));
}

fn make_cpu_texture(width: u32, height: u32) -> Image {
    let mut image = Image::new_fill(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0, 0, 0, 0],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    image
}

fn make_render_target(width: u32, height: u32) -> Image {
    let mut image = Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None);
    image.sampler = ImageSampler::nearest();
    image
}

fn camera_int_pos(cam: &WorldCameraState) -> Vec2 {
    Vec2::new(cam.position.x.floor(), cam.position.y.floor())
}

fn camera_frac(cam: &WorldCameraState) -> Vec2 {
    Vec2::new(
        cam.position.x - cam.position.x.floor(),
        cam.position.y - cam.position.y.floor(),
    )
}

#[allow(clippy::type_complexity)]
fn camera_move(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut cam: ResMut<WorldCameraState>,
    mut transforms: ParamSet<(
        Single<&mut Transform, With<WorldCamera>>,
        Single<&mut Transform, With<VirtualCanvas>>,
    )>,
    window: Single<&Window, With<PrimaryWindow>>,
) {
    let mut delta = Vec2::ZERO;
    if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
        delta.y += 1.0;
    }
    if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
        delta.y -= 1.0;
    }
    if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
        delta.x -= 1.0;
    }
    if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
        delta.x += 1.0;
    }
    if delta != Vec2::ZERO {
        delta = delta.normalize() * CAMERA_SPEED * time.delta_secs();
        cam.position += delta;
    }

    let half_w = VIRTUAL_WIDTH as f32 * 0.5;
    let half_h = VIRTUAL_HEIGHT as f32 * 0.5;
    cam.position.x = cam.position.x.clamp(half_w, WORLD_WIDTH as f32 - half_w);
    cam.position.y = cam.position.y.clamp(half_h, WORLD_HEIGHT as f32 - half_h);

    let int_pos = camera_int_pos(&cam);
    {
        let mut tf = transforms.p0();
        tf.translation.x = int_pos.x;
        tf.translation.y = int_pos.y;
    }

    let frac = camera_frac(&cam);
    let scale = integer_scale(window.width(), window.height());
    {
        let mut canvas_tf = transforms.p1();
        canvas_tf.translation.x = -frac.x * scale;
        canvas_tf.translation.y = -frac.y * scale;
        // KARAR: tam sayı ölçek Projection yerine canvas Transform — Bevy B0001 önlenir.
        canvas_tf.scale = Vec3::splat(scale);
    }
}

fn select_material(keys: Res<ButtonInput<KeyCode>>, mut selected: ResMut<SelectedMaterial>) {
    for (key, id) in MATERIAL_KEYS.iter().zip(ALL_MATERIALS) {
        if keys.just_pressed(*key) {
            selected.0 = id;
        }
    }
    if keys.just_pressed(KeyCode::KeyE) {
        selected.0 = EMPTY;
    }
}

/// Boşluk duraklat, `.` tek adım, `[`/`]`/tekerlek fırça, F1–F4 sahne, F5 test sahnesi, R yenile.
#[allow(clippy::too_many_arguments)]
fn sandbox_controls(
    keys: Res<ButtonInput<KeyCode>>,
    scroll: Res<AccumulatedMouseScroll>,
    mut sb: ResMut<Sandbox>,
    mut world: ResMut<SimWorld>,
    mut clock: ResMut<SimClock>,
    mut cam: ResMut<WorldCameraState>,
    mut chunk_textures: ResMut<ChunkTextures>,
) {
    if keys.just_pressed(KeyCode::Space) {
        sb.paused = !sb.paused;
    }
    if keys.just_pressed(KeyCode::Period) {
        sb.paused = true;
        sb.step_once = true;
    }
    let mut brush = sb.brush;
    if keys.just_pressed(KeyCode::BracketLeft) {
        brush -= 1;
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        brush += 1;
    }
    if scroll.delta.y > 0.0 {
        brush += 1;
    } else if scroll.delta.y < 0.0 {
        brush -= 1;
    }
    sb.brush = brush.clamp(1, BRUSH_MAX);

    let mut load: Option<Option<usize>> = None;
    for (i, key) in SCENE_KEYS.iter().enumerate() {
        if keys.just_pressed(*key) {
            load = Some(Some(i));
        }
    }
    if keys.just_pressed(KeyCode::F5) {
        load = Some(None);
    }
    if keys.just_pressed(KeyCode::KeyR) {
        load = Some(sb.scene);
    }
    if let Some(scene) = load {
        world.0 = match scene {
            Some(i) => scenes::build(i, 7),
            None => PixelWorld::test_scene(TEST_SCENE_SEED),
        };
        sb.scene = scene;
        clock.acc = 0.0;
        // Yeni dünya: görünür chunk'lar bir sonraki yüklemede tam blit (S1.1 giriş yolu).
        chunk_textures.was_visible.fill(false);
        cam.position = match scene {
            Some(_) => Vec2::new(scenes::VIEW_W as f32 * 0.5, scenes::VIEW_H as f32 * 0.5),
            None => WorldCameraState::default().position,
        };
    }
}

fn tick_sim(
    time: Res<Time>,
    mut clock: ResMut<SimClock>,
    mut world: ResMut<SimWorld>,
    mut timings: ResMut<FramePhaseTimings>,
    mut sb: ResMut<Sandbox>,
) {
    let t0 = Instant::now();
    if sb.paused {
        clock.acc = 0.0;
        if sb.step_once {
            sb.step_once = false;
            sand_sim::step(&mut world.0);
        }
    } else {
        advance_timestep(&mut clock.acc, time.delta_secs_f64(), &mut world.0, |_| {});
    }
    black_box(&world.0);
    timings.sim_ms = t0.elapsed().as_secs_f64() * 1000.0;
}

fn paint_input(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<&Window, With<PrimaryWindow>>,
    cam_state: Res<WorldCameraState>,
    selected: Res<SelectedMaterial>,
    sb: Res<Sandbox>,
    mut world: ResMut<SimWorld>,
) {
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let erase =
        buttons.pressed(MouseButton::Middle) || (buttons.pressed(MouseButton::Left) && shift);
    let paint = buttons.pressed(MouseButton::Left) && !shift;
    let stone = buttons.pressed(MouseButton::Right);
    if !erase && !paint && !stone {
        return;
    }

    let Some(cursor) = window.cursor_position() else {
        return;
    };

    // Ekran → 640×360 sanal tuval (letterbox + tam sayı ölçek); ScreenCamera sorgusu yok (B0001).
    let scale = integer_scale(window.width(), window.height());
    let canvas_w = VIRTUAL_WIDTH as f32 * scale;
    let canvas_h = VIRTUAL_HEIGHT as f32 * scale;
    let offset_x = (window.width() - canvas_w) * 0.5;
    let offset_y = (window.height() - canvas_h) * 0.5;
    let canvas_x = (cursor.x - offset_x) / scale - VIRTUAL_WIDTH as f32 * 0.5;
    let canvas_y = VIRTUAL_HEIGHT as f32 * 0.5 - (cursor.y - offset_y) / scale;

    let int_cam = camera_int_pos(&cam_state);
    let frac = camera_frac(&cam_state);
    let wx = (int_cam.x + canvas_x + frac.x).floor() as i32;
    let wy = (int_cam.y + canvas_y + frac.y).floor() as i32;

    let material = if erase {
        EMPTY
    } else if stone {
        STONE
    } else {
        selected.0
    };
    // Dolu hücreye yalnız silgi ve tepkenler (asit/ateş/lav) yazar: su dökerken duvar silinmez.
    let r = sb.brush;
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy > r * r {
                continue;
            }
            let (x, y) = (wx + dx, wy + dy);
            let here = world.0.material(x, y);
            if (material.is_empty() || here.is_empty() || is_reactant(material)) && here != material
            {
                world.0.paint_disk(x, y, 0, material);
            }
        }
    }
}

fn visible_chunk_range(cam: &WorldCameraState) -> (usize, usize, usize, usize) {
    let int_cam = camera_int_pos(cam);
    let half_w = VIRTUAL_WIDTH as f32 * 0.5;
    let half_h = VIRTUAL_HEIGHT as f32 * 0.5;
    let min_x = (int_cam.x - half_w - CHUNK_SIZE as f32).max(0.0) as usize;
    let max_x = (int_cam.x + half_w + CHUNK_SIZE as f32).min(WORLD_WIDTH as f32) as usize;
    let min_y = (int_cam.y - half_h - CHUNK_SIZE as f32).max(0.0) as usize;
    let max_y = (int_cam.y + half_h + CHUNK_SIZE as f32).min(WORLD_HEIGHT as f32) as usize;
    let cx0 = min_x / CHUNK_SIZE;
    let cx1 = (max_x / CHUNK_SIZE).min(WORLD_CHUNKS_X - 1);
    let cy0 = min_y / CHUNK_SIZE;
    let cy1 = (max_y / CHUNK_SIZE).min(WORLD_CHUNKS_Y - 1);
    (cx0, cx1, cy0, cy1)
}

fn upload_dirty_chunks(
    world: Res<SimWorld>,
    cam: Res<WorldCameraState>,
    mut chunk_textures: ResMut<ChunkTextures>,
    mut images: ResMut<Assets<Image>>,
    mut timings: ResMut<FramePhaseTimings>,
    mut guard_tick: Local<u32>,
) {
    let t0 = Instant::now();
    let (cx0, cx1, cy0, cy1) = visible_chunk_range(&cam);
    let mut visible = Vec::with_capacity(16);
    for cy in cy0..=cy1 {
        for cx in cx0..=cx1 {
            visible.push((cx, cy));
            let idx = PixelWorld::chunk_index(cx, cy);
            let entered = !chunk_textures.was_visible[idx];
            let meta = world.0.chunk_meta(cx, cy);
            let kind = ChunkUploadKind::decide(
                entered,
                meta.dirty,
                meta.dirty_gen,
                chunk_textures.last_dirty_gen[idx],
            );
            if kind.is_skip() {
                continue;
            }
            let Some(mut image) = images.get_mut(&chunk_textures.handles[idx]) else {
                continue;
            };
            let Some(data) = image.data.as_mut() else {
                continue;
            };
            // KARAR S1.1: giriş → tam blit (`write_rgba_rect_into_chunk` Y-flip).
            kind.blit(world.0.chunk(cx, cy), data);
            chunk_textures.last_dirty_gen[idx] = meta.dirty_gen;
        }
    }
    chunk_textures.was_visible.fill(false);
    for &(cx, cy) in &visible {
        chunk_textures.was_visible[PixelWorld::chunk_index(cx, cy)] = true;
    }

    // INV-R: debug'da görünür chunk'larda round-robin tam karşılaştırma.
    // 1 chunk / 8 kare ≈ 16k piksel; tüm görünür küme her karede ~10ms+ olurdu.
    *guard_tick = guard_tick.wrapping_add(1);
    #[cfg(debug_assertions)]
    {
        if (*guard_tick).is_multiple_of(8) && !visible.is_empty() {
            let (cx, cy) = visible[(*guard_tick as usize / 8) % visible.len()];
            let idx = PixelWorld::chunk_index(cx, cy);
            if let Some(image) = images.get(&chunk_textures.handles[idx]) {
                if let Some(data) = image.data.as_ref() {
                    let n = world.0.chunk(cx, cy).rgba_mismatch_count(data);
                    debug_assert_eq!(n, 0, "INV-R texture≠world chunk=({cx},{cy}) mismatches={n}");
                }
            }
        }
    }

    black_box(&chunk_textures.last_dirty_gen);
    timings.upload_ms = t0.elapsed().as_secs_f64() * 1000.0;
}

fn integer_scale(width: f32, height: f32) -> f32 {
    let sx = (width / VIRTUAL_WIDTH as f32).floor();
    let sy = (height / VIRTUAL_HEIGHT as f32).floor();
    sx.min(sy).max(1.0)
}

/// 60 karelik pencere ortalaması — 60 Hz sim bazı karelerde 0 ms; bütçe payı ortalama ile okunur.
#[derive(Default)]
struct TitleAvg {
    sim: f64,
    upload: f64,
    other: f64,
    sim_max: f64,
    n: u32,
    shown_sim: f64,
    shown_upload: f64,
    shown_other: f64,
}

fn update_title(
    diagnostics: Res<DiagnosticsStore>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    world: Res<SimWorld>,
    selected: Res<SelectedMaterial>,
    sb: Res<Sandbox>,
    timings: Res<FramePhaseTimings>,
    mut avg: Local<TitleAvg>,
) {
    let fps = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FPS)
        .and_then(bevy::diagnostic::Diagnostic::smoothed)
        .unwrap_or(0.0);
    let frame_ms = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FRAME_TIME)
        .and_then(bevy::diagnostic::Diagnostic::value)
        .unwrap_or(0.0);
    let sim = timings.sim_ms;
    let upload = timings.upload_ms;
    let other = (frame_ms - sim - upload).max(0.0);

    avg.sim += sim;
    avg.upload += upload;
    avg.other += other;
    avg.sim_max = avg.sim_max.max(sim);
    avg.n += 1;
    if avg.n == 60 {
        let n = f64::from(avg.n);
        avg.shown_sim = avg.sim / n;
        avg.shown_upload = avg.upload / n;
        avg.shown_other = avg.other / n;
        eprintln!(
            "sim: {:.2} ms (max {:.2}) | upload: {:.2} ms | render/diğer: {:.2} ms | {:.0} fps | {}/{} awake | {} cells/tick",
            avg.shown_sim,
            avg.sim_max,
            avg.shown_upload,
            avg.shown_other,
            fps,
            world.0.awake_chunk_count(),
            WORLD_CHUNKS_X * WORLD_CHUNKS_Y,
            world.0.last_cells_visited,
        );
        avg.sim = 0.0;
        avg.upload = 0.0;
        avg.other = 0.0;
        avg.sim_max = 0.0;
        avg.n = 0;
    }

    let sim = avg.shown_sim;
    let upload = avg.shown_upload;
    let other = avg.shown_other;
    let awake = world.0.awake_chunk_count();
    let total = WORLD_CHUNKS_X * WORLD_CHUNKS_Y;
    let visited = world.0.last_cells_visited;
    let mat = if selected.0.is_empty() {
        "Silgi"
    } else {
        MATERIALS.name(selected.0)
    };
    let brush = sb.brush;
    let scene = sb.scene.map_or("test sahnesi", |i| scenes::SCENES[i].0);
    let state = if sb.paused { "DURAKLATILDI | " } else { "" };
    window.title = format!(
        "strata — {state}{scene} | {mat} ({brush} px) | {fps:.0} fps | sim: {sim:.2} ms | upload: {upload:.2} ms | render/diğer: {other:.2} ms | {awake}/{total} awake | {visited} cells/tick"
    );
}
