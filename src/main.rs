mod config;
mod core;
mod i18n;

slint::include_modules!();

use config::{scale_from_index, UiConfig};
use core::analyzer::{detect_speech_transitions, get_video_metadata};
use core::preview_engine::{
    build_proxy_cache, fit_dimensions_even, PreviewData, PREVIEW_LIMIT_SECS, PREVIEW_MAX_FPS,
    PREVIEW_MAX_H, PREVIEW_MAX_W,
};
use core::renderer::render_zoomed_video;
use core::timeline_export::{export_timeline, ExportFormat};
use core::zoom_engine::{build_zoom_keyframes, ZoomMode};
use i18n::Lang;
use slint::{
    CloseRequestResponse, ComponentHandle, Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, Timer,
    TimerMode, VecModel,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
enum StatusKind {
    SelectVideo,
    VideoLoaded,
    InvalidInput,
    InvalidOutput,
    SamePath,
    AnalyzingAudio,
    TrackingFace,
    Rendering,
    Finalizing,
    ExportingTimeline,
    Done,
    DoneTimeline,
    Error(String),
}

struct AppState {
    ui_config: UiConfig,
    main_launched: bool,
    status_kind: StatusKind,
    zoom_scale: f64,
    min_interval: f64,
    preview_data: Option<PreviewData>,
    needs_reanalysis: bool,
    current_time: f64,
    is_playing: bool,
    play_start_wall: Instant,
    play_start_media: f64,
    timer: Timer,
}

thread_local! {
    static UI_STATE: RefCell<std::rc::Weak<RefCell<AppState>>> =
        RefCell::new(std::rc::Weak::new());
}

impl AppState {
    fn new(ui_config: UiConfig, main_launched: bool) -> Self {
        Self {
            ui_config,
            main_launched,
            status_kind: StatusKind::SelectVideo,
            zoom_scale: 1.22,
            min_interval: 3.5,
            preview_data: None,
            needs_reanalysis: true,
            current_time: 0.0,
            is_playing: false,
            play_start_wall: Instant::now(),
            play_start_media: 0.0,
            timer: Timer::default(),
        }
    }

    fn lang(&self) -> Lang {
        Lang::from_index(self.ui_config.lang)
    }
}

fn format_time(sec: f64) -> String {
    let total = sec.max(0.0);
    let mins = (total / 60.0).floor() as u32;
    let rem = total - (mins as f64 * 60.0);
    format!("{mins:02}:{rem:04.1}")
}

fn apply_status(ui: &AppWindow, state: &AppState) {
    let lang = state.lang();
    let (text, is_err) = match &state.status_kind {
        StatusKind::SelectVideo => (lang.status_select_video().to_string(), false),
        StatusKind::VideoLoaded => (lang.status_video_loaded().to_string(), false),
        StatusKind::InvalidInput => (lang.status_invalid_input().to_string(), true),
        StatusKind::InvalidOutput => (lang.status_invalid_output().to_string(), true),
        StatusKind::SamePath => (lang.status_same_path().to_string(), true),
        StatusKind::AnalyzingAudio => (lang.status_analyzing_audio().to_string(), false),
        StatusKind::TrackingFace => (lang.status_tracking_face().to_string(), false),
        StatusKind::Rendering => (lang.status_rendering().to_string(), false),
        StatusKind::Finalizing => (lang.status_finalizing().to_string(), false),
        StatusKind::ExportingTimeline => (lang.status_exporting_timeline().to_string(), false),
        StatusKind::Done => (lang.status_done().to_string(), false),
        StatusKind::DoneTimeline => (lang.status_done_timeline().to_string(), false),
        StatusKind::Error(err) => (lang.status_error(err), true),
    };
    ui.set_status_error(is_err);
    ui.set_status_text(text.into());
}

fn apply_ui_config(main_win: &AppWindow, welcome_win: &WelcomeWindow, cfg: &UiConfig) {
    let scale = scale_from_index(cfg.ui_scale_index);

    main_win.global::<I18n>().set_lang(cfg.lang);
    let m_theme = main_win.global::<Theme>();
    m_theme.set_dark_mode(cfg.dark_mode);
    m_theme.set_accent_index(cfg.accent_index);
    m_theme.set_ui_scale(scale);

    welcome_win.global::<I18n>().set_lang(cfg.lang);
    let w_theme = welcome_win.global::<Theme>();
    w_theme.set_dark_mode(cfg.dark_mode);
    w_theme.set_accent_index(cfg.accent_index);
    w_theme.set_ui_scale(scale);

    welcome_win.set_ui_scale_index(cfg.ui_scale_index);
    welcome_win.set_show_welcome_on_startup(cfg.show_welcome_on_startup);
    welcome_win.set_show_guide_default(cfg.show_guide_default);
}

fn refresh_localized_preview_labels(ui: &AppWindow, state: &AppState) {
    let lang = state.lang();
    if let Some(data) = state.preview_data.as_ref() {
        if data.full_duration > data.preview_duration + 0.1 {
            ui.set_clip_badge_text(
                lang.badge_clip_partial(&format_time(data.full_duration))
                    .into(),
            );
        } else {
            ui.set_clip_badge_text(lang.badge_clip_full().into());
        }
        let missing = ui.get_face_lock() && !data.has_face_model;
        ui.set_preview_hint(
            lang.preview_hint_ready(
                data.transitions.len(),
                data.preview_duration,
                data.proxy_w,
                data.proxy_h,
                missing,
            )
            .into(),
        );
        render_current_preview_frame(ui, state);
    } else {
        ui.set_preview_placeholder(lang.preview_no_video().into());
        ui.set_zoom_badge_text(lang.badge_wide().into());
        ui.set_clip_badge_text("30s".into());
        ui.set_preview_hint(lang.preview_hint_default().into());
    }
}

fn render_current_preview_frame(ui: &AppWindow, state: &AppState) {
    let Some(data) = state.preview_data.as_ref() else {
        return;
    };
    let lang = state.lang();
    let show_guide = ui.get_show_guide();
    let Some((rgb, pw, ph, scale)) = data.render_frame(state.current_time, show_guide) else {
        return;
    };

    let buf = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&rgb, pw, ph);
    ui.set_preview_image(Image::from_rgb8(buf));
    ui.set_has_preview_image(true);
    ui.set_timecode_text(
        format!(
            "{} / {}",
            format_time(state.current_time),
            format_time(data.preview_duration)
        )
        .into(),
    );
    let ratio = if data.preview_duration > 0.0 {
        (state.current_time / data.preview_duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    ui.set_timeline_progress(ratio);

    if scale > 1.001 {
        ui.set_zoom_badge_text(lang.badge_zoom_active(scale).into());
        ui.set_zoom_badge_active(true);
    } else {
        ui.set_zoom_badge_text(lang.badge_wide().into());
        ui.set_zoom_badge_active(false);
    }
}

fn stop_playback(ui: &AppWindow, state: &mut AppState) {
    state.is_playing = false;
    state.timer.stop();
    ui.set_is_playing(false);
}

fn trigger_preview_refresh(
    ui: &AppWindow,
    state_rc: &Rc<RefCell<AppState>>,
    preview_busy: &Arc<AtomicBool>,
    force: bool,
) {
    let input_path = ui.get_input_path().to_string().trim().to_string();
    if input_path.is_empty() || !Path::new(&input_path).is_file() {
        let mut st = state_rc.borrow_mut();
        stop_playback(ui, &mut st);
        st.preview_data = None;
        ui.set_has_preview_image(false);
        ui.set_preview_placeholder(st.lang().preview_no_video().into());
        return;
    }

    let (need_work, reuse_proxy, zoom_scale, min_interval, lang) = {
        let mut st = state_rc.borrow_mut();
        let video_changed = st
            .preview_data
            .as_ref()
            .is_none_or(|d| d.video_path != input_path);

        if video_changed {
            stop_playback(ui, &mut st);
            st.current_time = 0.0;
            st.needs_reanalysis = true;
        }

        let need = force || st.needs_reanalysis;
        let cached_proxy = if !video_changed {
            st.preview_data.as_ref().map(|d| {
                (
                    d.proxy_frames.clone(),
                    d.proxy_w,
                    d.proxy_h,
                    d.effective_fps,
                )
            })
        } else {
            None
        };

        (need, cached_proxy, st.zoom_scale, st.min_interval, st.lang())
    };

    if !need_work {
        let st = state_rc.borrow();
        render_current_preview_frame(ui, &st);
        return;
    }

    if preview_busy.swap(true, Ordering::SeqCst) {
        return;
    }

    {
        let mut st = state_rc.borrow_mut();
        stop_playback(ui, &mut st);
    }

    let mode = if ui.get_zoom_mode() == 1 {
        ZoomMode::Smooth
    } else {
        ZoomMode::Punch
    };
    let face_lock = ui.get_face_lock();

    ui.set_is_analyzing(true);
    ui.set_has_preview_image(false);
    ui.set_preview_placeholder(
        if reuse_proxy.is_none() {
            lang.preview_building_cache()
        } else {
            lang.preview_recalculating()
        }
        .into(),
    );

    let weak_ui = ui.as_weak();
    let busy_flag = Arc::clone(preview_busy);

    thread::spawn(move || {
        let result: Result<PreviewData, String> = (|| {
            let meta = get_video_metadata(&input_path)?;
            let preview_duration = meta.duration.min(PREVIEW_LIMIT_SECS);
            let effective_fps = meta.fps.min(PREVIEW_MAX_FPS).max(1.0);

            let (proxy_frames, proxy_w, proxy_h, eff_fps) =
                if let Some((frames, w, h, fps)) = reuse_proxy {
                    (frames, w, h, fps)
                } else {
                    let (pw, ph) =
                        fit_dimensions_even(meta.width, meta.height, PREVIEW_MAX_W, PREVIEW_MAX_H);
                    let frames =
                        build_proxy_cache(&input_path, pw, ph, effective_fps, preview_duration)?;
                    (frames, pw, ph, effective_fps)
                };

            let transitions = detect_speech_transitions(
                &input_path,
                min_interval,
                "-32dB",
                0.25,
                Some(preview_duration),
            )?;

            let (keyframes, has_face_model) = build_zoom_keyframes(
                &input_path,
                &meta,
                &transitions,
                preview_duration,
                zoom_scale,
                mode,
                face_lock,
                0.35,
            );

            Ok(PreviewData {
                video_path: input_path,
                proxy_w,
                proxy_h,
                effective_fps: eff_fps,
                full_duration: meta.duration,
                preview_duration,
                transitions,
                keyframes,
                proxy_frames,
                has_face_model,
            })
        })();

        busy_flag.store(false, Ordering::SeqCst);

        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak_ui.upgrade() else {
                return;
            };
            let Some(state_rc) = UI_STATE.with(|slot| slot.borrow().upgrade()) else {
                return;
            };
            ui.set_is_analyzing(false);

            match result {
                Ok(data) => {
                    let markers: Vec<f32> = data
                        .transitions
                        .iter()
                        .filter(|&&t| t > 0.0 && data.preview_duration > 0.0)
                        .map(|&t| (t / data.preview_duration).clamp(0.0, 1.0) as f32)
                        .collect();
                    ui.set_timeline_markers(ModelRc::new(VecModel::from(markers)));

                    let mut st = state_rc.borrow_mut();
                    st.needs_reanalysis = false;
                    st.current_time = st.current_time.min(data.preview_duration);
                    st.preview_data = Some(data);
                    refresh_localized_preview_labels(&ui, &st);
                }
                Err(err) => {
                    let lang = state_rc.borrow().lang();
                    ui.set_has_preview_image(false);
                    ui.set_preview_placeholder(lang.preview_error(&err).into());
                }
            }
        });
    });
}

fn main() -> Result<(), slint::PlatformError> {
    let main_win = AppWindow::new()?;
    let welcome_win = WelcomeWindow::new()?;

    let loaded_cfg = UiConfig::load();
    let show_welcome_now = loaded_cfg.show_welcome_on_startup;
    let initial_guide = loaded_cfg.show_guide_default;

    let state = Rc::new(RefCell::new(AppState::new(loaded_cfg, !show_welcome_now)));
    UI_STATE.with(|slot| *slot.borrow_mut() = Rc::downgrade(&state));

    {
        let st = state.borrow();
        apply_ui_config(&main_win, &welcome_win, &st.ui_config);
        main_win.set_show_guide(initial_guide);
        apply_status(&main_win, &st);
        refresh_localized_preview_labels(&main_win, &st);
    }

    let export_busy = Arc::new(AtomicBool::new(false));
    let preview_busy = Arc::new(AtomicBool::new(false));

    // ---- Janela de Boas-vindas ----
    {
        let m_weak = main_win.as_weak();
        let w_weak = welcome_win.as_weak();
        let st_rc = Rc::clone(&state);
        welcome_win.on_language_selected(move |idx| {
            let (Some(m), Some(w)) = (m_weak.upgrade(), w_weak.upgrade()) else {
                return;
            };
            let st = {
                let mut s = st_rc.borrow_mut();
                s.ui_config.lang = idx.clamp(0, 2);
                s.ui_config.save();
                s
            };
            m.global::<I18n>().set_lang(st.ui_config.lang);
            w.global::<I18n>().set_lang(st.ui_config.lang);
            apply_status(&m, &st);
            refresh_localized_preview_labels(&m, &st);
        });
    }

    {
        let m_weak = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        welcome_win.on_theme_changed(move |dark| {
            {
                let mut st = st_rc.borrow_mut();
                st.ui_config.dark_mode = dark;
                st.ui_config.save();
            }
            if let Some(m) = m_weak.upgrade() {
                m.global::<Theme>().set_dark_mode(dark);
            }
        });
    }

    {
        let m_weak = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        welcome_win.on_accent_changed(move |idx| {
            let clamped = idx.clamp(0, 3);
            {
                let mut st = st_rc.borrow_mut();
                st.ui_config.accent_index = clamped;
                st.ui_config.save();
            }
            if let Some(m) = m_weak.upgrade() {
                m.global::<Theme>().set_accent_index(clamped);
            }
        });
    }

    {
        let m_weak = main_win.as_weak();
        let w_weak = welcome_win.as_weak();
        let st_rc = Rc::clone(&state);
        welcome_win.on_scale_changed(move |idx| {
            let clamped = idx.clamp(0, 3);
            let scale = scale_from_index(clamped);
            {
                let mut st = st_rc.borrow_mut();
                st.ui_config.ui_scale_index = clamped;
                st.ui_config.save();
            }
            if let Some(m) = m_weak.upgrade() {
                m.global::<Theme>().set_ui_scale(scale);
            }
            if let Some(w) = w_weak.upgrade() {
                w.global::<Theme>().set_ui_scale(scale);
            }
        });
    }

    {
        let st_rc = Rc::clone(&state);
        welcome_win.on_startup_pref_changed(move |val| {
            let mut st = st_rc.borrow_mut();
            st.ui_config.show_welcome_on_startup = val;
            st.ui_config.save();
        });
    }

    {
        let m_weak = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        welcome_win.on_guide_default_changed(move |val| {
            {
                let mut st = st_rc.borrow_mut();
                st.ui_config.show_guide_default = val;
                st.ui_config.save();
            }
            if let Some(m) = m_weak.upgrade() {
                m.set_show_guide(val);
                let st = st_rc.borrow();
                render_current_preview_frame(&m, &st);
            }
        });
    }

    {
        let m_weak = main_win.as_weak();
        let w_weak = welcome_win.as_weak();
        let st_rc = Rc::clone(&state);
        welcome_win.on_reset_ui_prefs(move || {
            let (Some(m), Some(w)) = (m_weak.upgrade(), w_weak.upgrade()) else {
                return;
            };
            let st = {
                let mut s = st_rc.borrow_mut();
                s.ui_config = UiConfig::default();
                s.ui_config.save();
                s
            };
            apply_ui_config(&m, &w, &st.ui_config);
            m.set_show_guide(st.ui_config.show_guide_default);
            apply_status(&m, &st);
            refresh_localized_preview_labels(&m, &st);
        });
    }

    {
        let m_weak = main_win.as_weak();
        let w_weak = welcome_win.as_weak();
        let st_rc = Rc::clone(&state);
        welcome_win.on_continue_clicked(move || {
            let should_show_main = {
                let mut st = st_rc.borrow_mut();
                if !st.main_launched {
                    st.main_launched = true;
                    true
                } else {
                    false
                }
            };
            if should_show_main {
                if let Some(m) = m_weak.upgrade() {
                    let _ = m.show();
                }
            }
            if let Some(w) = w_weak.upgrade() {
                let _ = w.hide();
            }
        });
    }

    {
        let m_weak = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        welcome_win.window().on_close_requested(move || {
            let should_show_main = {
                let mut st = st_rc.borrow_mut();
                if !st.main_launched {
                    st.main_launched = true;
                    true
                } else {
                    false
                }
            };
            if should_show_main {
                if let Some(m) = m_weak.upgrade() {
                    let _ = m.show();
                }
            }
            CloseRequestResponse::HideWindow
        });
    }

    // ---- Janela Principal: Menus e Fechamento ----
    {
        let w_weak = welcome_win.as_weak();
        main_win.on_open_welcome(move || {
            if let Some(w) = w_weak.upgrade() {
                w.set_opened_from_menu(true);
                let _ = w.show();
            }
        });
    }

    {
        let m_weak = main_win.as_weak();
        let w_weak = welcome_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_quit_app(move || {
            if let Some(m) = m_weak.upgrade() {
                let mut st = st_rc.borrow_mut();
                stop_playback(&m, &mut st);
                let _ = m.hide();
            }
            if let Some(w) = w_weak.upgrade() {
                let _ = w.hide();
            }
            let _ = slint::quit_event_loop();
        });
    }

    {
        let m_weak = main_win.as_weak();
        let w_weak = welcome_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.window().on_close_requested(move || {
            if let Some(m) = m_weak.upgrade() {
                let mut st = st_rc.borrow_mut();
                stop_playback(&m, &mut st);
            }
            if let Some(w) = w_weak.upgrade() {
                let _ = w.hide();
            }
            let _ = slint::quit_event_loop();
            CloseRequestResponse::HideWindow
        });
    }

    // Alternar tema pela barra superior ou menu Tarefas (sincroniza Boas-vindas)
    {
        let w_weak = welcome_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_theme_changed(move |dark| {
            {
                let mut st = st_rc.borrow_mut();
                st.ui_config.dark_mode = dark;
                st.ui_config.save();
            }
            if let Some(w) = w_weak.upgrade() {
                w.global::<Theme>().set_dark_mode(dark);
            }
        });
    }

    // Troca do formato de exportação
    {
        let weak_ui = main_win.as_weak();
        main_win.on_export_format_changed(move |idx| {
            let Some(ui) = weak_ui.upgrade() else { return };
            let fmt = ExportFormat::from_index(idx);
            let current = ui.get_output_path().to_string();
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                let mut pb = PathBuf::from(trimmed);
                pb.set_extension(fmt.extension());
                ui.set_output_path(pb.to_string_lossy().to_string().into());
            }
        });
    }

    // Escolher vídeo original (já carrega a prévia de 30s ao lado)
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        let p_busy = Arc::clone(&preview_busy);
        main_win.on_browse_input(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let lang = st_rc.borrow().lang();
            let fmt = ExportFormat::from_index(ui.get_export_format());
            if let Some(path) = rfd::FileDialog::new()
                .set_title(lang.dialog_pick_video())
                .add_filter(lang.filter_videos(), &["mp4", "mov", "mkv", "avi", "webm"])
                .pick_file()
            {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("video");
                let out_path = path.with_file_name(format!("{stem}_zoom.{}", fmt.extension()));

                ui.set_input_path(path.to_string_lossy().to_string().into());
                ui.set_output_path(out_path.to_string_lossy().to_string().into());

                {
                    let mut st = st_rc.borrow_mut();
                    st.status_kind = StatusKind::VideoLoaded;
                    st.needs_reanalysis = true;
                    apply_status(&ui, &st);
                }
                trigger_preview_refresh(&ui, &st_rc, &p_busy, true);
            }
        });
    }

    // Escolher onde salvar
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_browse_output(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let lang = st_rc.borrow().lang();
            let fmt = ExportFormat::from_index(ui.get_export_format());
            let current = ui.get_output_path().to_string();
            let mut dialog = rfd::FileDialog::new()
                .set_title(lang.dialog_save_output(fmt))
                .add_filter(lang.filter_output(fmt), &[fmt.extension()]);

            if !current.trim().is_empty() {
                let p = Path::new(current.trim());
                if let Some(dir) = p.parent() {
                    if dir.is_dir() {
                        dialog = dialog.set_directory(dir);
                    }
                }
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    dialog = dialog.set_file_name(name);
                }
            }

            if let Some(mut saved) = dialog.save_file() {
                if saved
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_none_or(|e| !e.eq_ignore_ascii_case(fmt.extension()))
                {
                    saved.set_extension(fmt.extension());
                }
                ui.set_output_path(saved.to_string_lossy().to_string().into());
            }
        });
    }

    // Stepper de Zoom
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_zoom_step(move |delta| {
            let Some(ui) = weak_ui.upgrade() else { return };
            let mut st = st_rc.borrow_mut();
            st.zoom_scale = ((st.zoom_scale + delta as f64 * 0.02) * 100.0).round() / 100.0;
            st.zoom_scale = st.zoom_scale.clamp(1.10, 1.60);
            st.needs_reanalysis = true;
            ui.set_zoom_scale_text(format!("{:.2}x", st.zoom_scale).into());
        });
    }

    // Stepper de Intervalo
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_interval_step(move |delta| {
            let Some(ui) = weak_ui.upgrade() else { return };
            let mut st = st_rc.borrow_mut();
            st.min_interval = ((st.min_interval + delta as f64 * 0.5) * 10.0).round() / 10.0;
            st.min_interval = st.min_interval.clamp(1.5, 10.0);
            st.needs_reanalysis = true;
            ui.set_interval_text(format!("{:.1}s", st.min_interval).into());
        });
    }

    // Alteração de modo / face lock
    {
        let st_rc = Rc::clone(&state);
        main_win.on_params_changed(move || {
            st_rc.borrow_mut().needs_reanalysis = true;
        });
    }

    // Guia de Corte ao vivo na pré-visualização
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_guide_toggled(move |_| {
            let Some(ui) = weak_ui.upgrade() else { return };
            let st = st_rc.borrow();
            render_current_preview_frame(&ui, &st);
        });
    }

    // Seek na timeline
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_preview_seek(move |ratio| {
            let Some(ui) = weak_ui.upgrade() else { return };
            let mut st = st_rc.borrow_mut();
            if let Some(dur) = st.preview_data.as_ref().map(|d| d.preview_duration) {
                st.current_time = (ratio as f64 * dur).clamp(0.0, dur);
                if st.is_playing {
                    st.play_start_wall = Instant::now();
                    st.play_start_media = st.current_time;
                }
                render_current_preview_frame(&ui, &st);
            }
        });
    }

    // Corte anterior
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_preview_prev_cut(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let mut st = st_rc.borrow_mut();
            if let Some(data) = st.preview_data.as_ref() {
                let target = data
                    .transitions
                    .iter()
                    .copied()
                    .filter(|&t| t < st.current_time - 0.15)
                    .last()
                    .unwrap_or(0.0);
                st.current_time = target;
                if st.is_playing {
                    st.play_start_wall = Instant::now();
                    st.play_start_media = target;
                }
                render_current_preview_frame(&ui, &st);
            }
        });
    }

    // Próximo corte
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_preview_next_cut(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let mut st = st_rc.borrow_mut();
            if let Some(data) = st.preview_data.as_ref() {
                let target = data
                    .transitions
                    .iter()
                    .copied()
                    .find(|&t| t > st.current_time + 0.15)
                    .unwrap_or(0.0);
                st.current_time = target;
                if st.is_playing {
                    st.play_start_wall = Instant::now();
                    st.play_start_media = target;
                }
                render_current_preview_frame(&ui, &st);
            }
        });
    }

    // Recalcular prévia
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        let p_busy = Arc::clone(&preview_busy);
        main_win.on_preview_recalculate(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            trigger_preview_refresh(&ui, &st_rc, &p_busy, true);
        });
    }

    // Play / Pause sincronizado por relógio real
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        main_win.on_preview_toggle_play(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let mut st = st_rc.borrow_mut();
            if st.preview_data.is_none() {
                return;
            }
            if st.is_playing {
                stop_playback(&ui, &mut st);
                return;
            }

            let dur = st.preview_data.as_ref().unwrap().preview_duration;
            if st.current_time >= (dur - 0.05).max(0.0) {
                st.current_time = 0.0;
            }

            st.is_playing = true;
            st.play_start_wall = Instant::now();
            st.play_start_media = st.current_time;
            ui.set_is_playing(true);

            let weak_tick = ui.as_weak();
            let st_tick = Rc::downgrade(&st_rc);
            st.timer
                .start(TimerMode::Repeated, Duration::from_millis(24), move || {
                    let (Some(ui), Some(st_rc)) = (weak_tick.upgrade(), st_tick.upgrade()) else {
                        return;
                    };
                    let mut st = st_rc.borrow_mut();
                    if !st.is_playing {
                        return;
                    }
                    let Some(dur) = st.preview_data.as_ref().map(|d| d.preview_duration) else {
                        stop_playback(&ui, &mut st);
                        return;
                    };

                    let elapsed = st.play_start_wall.elapsed().as_secs_f64();
                    st.current_time = st.play_start_media + elapsed;

                    if st.current_time >= dur {
                        st.current_time = dur;
                        render_current_preview_frame(&ui, &st);
                        stop_playback(&ui, &mut st);
                        return;
                    }

                    render_current_preview_frame(&ui, &st);
                });
        });
    }

    // Exportação em thread separada (MP4, .fcpxml, .xml ou .otio)
    {
        let weak_ui = main_win.as_weak();
        let st_rc = Rc::clone(&state);
        let e_busy = Arc::clone(&export_busy);
        main_win.on_start_export(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let input_path = ui.get_input_path().to_string().trim().to_string();
            let mut output_path = ui.get_output_path().to_string().trim().to_string();
            let export_format = ExportFormat::from_index(ui.get_export_format());

            if input_path.is_empty() || !Path::new(&input_path).is_file() {
                let mut st = st_rc.borrow_mut();
                st.status_kind = StatusKind::InvalidInput;
                apply_status(&ui, &st);
                return;
            }
            if output_path.is_empty() {
                let mut st = st_rc.borrow_mut();
                st.status_kind = StatusKind::InvalidOutput;
                apply_status(&ui, &st);
                return;
            }
            if !output_path
                .to_lowercase()
                .ends_with(export_format.dot_extension())
            {
                output_path.push_str(export_format.dot_extension());
                ui.set_output_path(output_path.clone().into());
            }

            if let (Ok(in_can), Ok(out_can)) = (
                Path::new(&input_path).canonicalize(),
                Path::new(&output_path).canonicalize(),
            ) {
                if in_can == out_can {
                    let mut st = st_rc.borrow_mut();
                    st.status_kind = StatusKind::SamePath;
                    apply_status(&ui, &st);
                    return;
                }
            }

            if e_busy.swap(true, Ordering::SeqCst) {
                return;
            }

            let (zoom_scale, min_interval) = {
                let mut st = st_rc.borrow_mut();
                stop_playback(&ui, &mut st);
                st.status_kind = StatusKind::AnalyzingAudio;
                apply_status(&ui, &st);
                (st.zoom_scale, st.min_interval)
            };
            let mode = if ui.get_zoom_mode() == 1 {
                ZoomMode::Smooth
            } else {
                ZoomMode::Punch
            };
            let face_lock = ui.get_face_lock();
            let full_video = ui.get_full_video();

            ui.set_is_exporting(true);
            ui.set_progress(0.0);
            ui.set_progress_text("0%".into());

            let weak_cb = ui.as_weak();
            let busy_flag = Arc::clone(&e_busy);

            thread::spawn(move || {
                let res: Result<(), String> = (|| {
                    let meta = get_video_metadata(&input_path)?;
                    let target_duration = if full_video {
                        meta.duration
                    } else {
                        meta.duration.min(PREVIEW_LIMIT_SECS)
                    };
                    let max_dur_arg = if full_video {
                        None
                    } else {
                        Some(target_duration)
                    };

                    let transitions = detect_speech_transitions(
                        &input_path,
                        min_interval,
                        "-32dB",
                        0.25,
                        max_dur_arg,
                    )?;

                    let weak_msg = weak_cb.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let (Some(ui), Some(state_rc)) = (
                            weak_msg.upgrade(),
                            UI_STATE.with(|slot| slot.borrow().upgrade()),
                        ) {
                            let mut st = state_rc.borrow_mut();
                            st.status_kind = StatusKind::TrackingFace;
                            apply_status(&ui, &st);
                            ui.set_progress(if export_format.is_timeline() {
                                0.35
                            } else {
                                0.05
                            });
                            ui.set_progress_text(
                                if export_format.is_timeline() {
                                    "35%"
                                } else {
                                    "5%"
                                }
                                .into(),
                            );
                        }
                    });

                    let (keyframes, _) = build_zoom_keyframes(
                        &input_path,
                        &meta,
                        &transitions,
                        target_duration,
                        zoom_scale,
                        mode,
                        face_lock,
                        0.35,
                    );

                    if export_format.is_timeline() {
                        let weak_t = weak_cb.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let (Some(ui), Some(state_rc)) = (
                                weak_t.upgrade(),
                                UI_STATE.with(|slot| slot.borrow().upgrade()),
                            ) {
                                let mut st = state_rc.borrow_mut();
                                st.status_kind = StatusKind::ExportingTimeline;
                                apply_status(&ui, &st);
                                ui.set_progress(0.75);
                                ui.set_progress_text("75%".into());
                            }
                        });

                        export_timeline(
                            export_format,
                            &input_path,
                            &output_path,
                            &meta,
                            &transitions,
                            &keyframes,
                            target_duration,
                            mode,
                        )
                    } else {
                        render_zoomed_video(
                            &input_path,
                            &output_path,
                            &meta,
                            &keyframes,
                            max_dur_arg,
                            |pct| {
                                let weak_p = weak_cb.clone();
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let (Some(ui), Some(state_rc)) = (
                                        weak_p.upgrade(),
                                        UI_STATE.with(|slot| slot.borrow().upgrade()),
                                    ) {
                                        let mut st = state_rc.borrow_mut();
                                        st.status_kind = if (97..100).contains(&pct) {
                                            StatusKind::Finalizing
                                        } else {
                                            StatusKind::Rendering
                                        };
                                        apply_status(&ui, &st);
                                        ui.set_progress(pct as f32 / 100.0);
                                        ui.set_progress_text(format!("{pct}%").into());
                                    }
                                });
                            },
                        )
                    }
                })();

                busy_flag.store(false, Ordering::SeqCst);

                let _ = slint::invoke_from_event_loop(move || {
                    let (Some(ui), Some(state_rc)) = (
                        weak_cb.upgrade(),
                        UI_STATE.with(|slot| slot.borrow().upgrade()),
                    ) else {
                        return;
                    };
                    ui.set_is_exporting(false);
                    let mut st = state_rc.borrow_mut();
                    match res {
                        Ok(()) => {
                            st.status_kind = if export_format.is_timeline() {
                                StatusKind::DoneTimeline
                            } else {
                                StatusKind::Done
                            };
                            ui.set_progress(1.0);
                            ui.set_progress_text("100%".into());
                        }
                        Err(err) => {
                            st.status_kind = StatusKind::Error(err);
                        }
                    }
                    apply_status(&ui, &st);
                });
            });
        });
    }

    if show_welcome_now {
        welcome_win.set_opened_from_menu(false);
        welcome_win.show()?;
    } else {
        main_win.show()?;
    }

    slint::run_event_loop_until_quit()
}
