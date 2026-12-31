mod core;

slint::include_modules!();

use core::analyzer::{detect_speech_transitions, get_video_metadata};
use core::preview_engine::{
    build_proxy_cache, fit_dimensions_even, PreviewData, PREVIEW_LIMIT_SECS, PREVIEW_MAX_FPS,
    PREVIEW_MAX_H, PREVIEW_MAX_W,
};
use core::renderer::render_zoomed_video;
use core::zoom_engine::{build_zoom_keyframes, ZoomMode};
use slint::{
    ComponentHandle, Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel,
};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

thread_local! {
    static UI_STATE: RefCell<std::rc::Weak<RefCell<AppState>>> =
        RefCell::new(std::rc::Weak::new());
}

struct AppState {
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

impl Default for AppState {
    fn default() -> Self {
        Self {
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
}

fn format_time(sec: f64) -> String {
    let total = sec.max(0.0);
    let mins = (total / 60.0).floor() as u32;
    let rem = total - (mins as f64 * 60.0);
    format!("{mins:02}:{rem:04.1}")
}

fn render_current_preview_frame(ui: &AppWindow, state: &AppState) {
    let Some(data) = state.preview_data.as_ref() else {
        return;
    };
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
        ui.set_zoom_badge_text(format!("{scale:.2}x • Zoom Ativo").into());
        ui.set_zoom_badge_active(true);
    } else {
        ui.set_zoom_badge_text("1.00x • Plano Aberto".into());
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
        ui.set_preview_placeholder(
            "Nenhum vídeo selecionado. Escolha um arquivo na aba Configurar.".into(),
        );
        return;
    }

    let (need_work, reuse_proxy, zoom_scale, min_interval) = {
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

        (need, cached_proxy, st.zoom_scale, st.min_interval)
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
            "Preparando cache rápido de 30s e analisando cortes..."
        } else {
            "Recalculando pontos de zoom..."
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

            let (proxy_frames, proxy_w, proxy_h, eff_fps) = if let Some((frames, w, h, fps)) =
                reuse_proxy
            {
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

                    let count = data.transitions.len();
                    if data.full_duration > data.preview_duration + 0.1 {
                        ui.set_clip_badge_text(
                            format!("Prévia 30s de {}", format_time(data.full_duration)).into(),
                        );
                    } else {
                        ui.set_clip_badge_text("Vídeo completo".into());
                    }

                    let model_note = if ui.get_face_lock() && !data.has_face_model {
                        " • Modelo facial ausente (usando centro superior)"
                    } else {
                        ""
                    };
                    ui.set_preview_hint(
                        format!(
                            "{count} cortes em {:.1}s (cache em RAM: {}x{}){model_note}",
                            data.preview_duration, data.proxy_w, data.proxy_h
                        )
                        .into(),
                    );

                    let mut st = state_rc.borrow_mut();
                    st.needs_reanalysis = false;
                    st.current_time = st.current_time.min(data.preview_duration);
                    st.preview_data = Some(data);
                    render_current_preview_frame(&ui, &st);
                }
                Err(err) => {
                    ui.set_has_preview_image(false);
                    ui.set_preview_placeholder(format!("Erro ao gerar prévia:\n{err}").into());
                }
            }
        });
    });
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let state = Rc::new(RefCell::new(AppState::default()));
    UI_STATE.with(|slot| *slot.borrow_mut() = Rc::downgrade(&state));
    let export_busy = Arc::new(AtomicBool::new(false));
    let preview_busy = Arc::new(AtomicBool::new(false));

    // Alternar abas
    {
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        let p_busy = Arc::clone(&preview_busy);
        ui.on_tab_changed(move |idx| {
            let Some(ui) = weak_ui.upgrade() else { return };
            if idx == 0 {
                let mut st = st_rc.borrow_mut();
                stop_playback(&ui, &mut st);
            } else {
                trigger_preview_refresh(&ui, &st_rc, &p_busy, false);
            }
        });
    }

    // Escolher vídeo original
    {
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        ui.on_browse_input(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Selecione o vídeo original")
                .add_filter("Arquivos de Vídeo", &["mp4", "mov", "mkv", "avi", "webm"])
                .pick_file()
            {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("video");
                let out_path = path.with_file_name(format!("{stem}_zoom.mp4"));

                ui.set_input_path(path.to_string_lossy().to_string().into());
                ui.set_output_path(out_path.to_string_lossy().to_string().into());
                ui.set_status_error(false);
                ui.set_status_text(
                    "Vídeo carregado. Abra a prévia de 30s ou exporte.".into(),
                );
                state_mark_dirty(&st_rc);
            }
        });
    }

    // Escolher onde salvar
    {
        let weak_ui = ui.as_weak();
        ui.on_browse_output(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let current = ui.get_output_path().to_string();
            let mut dialog = rfd::FileDialog::new()
                .set_title("Escolha onde salvar o vídeo final")
                .add_filter("Vídeo MP4", &["mp4"]);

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
                if saved.extension().is_none() {
                    saved.set_extension("mp4");
                }
                ui.set_output_path(saved.to_string_lossy().to_string().into());
            }
        });
    }

    // Stepper de Zoom
    {
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        ui.on_zoom_step(move |delta| {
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
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        ui.on_interval_step(move |delta| {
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
        ui.on_params_changed(move || {
            state_mark_dirty(&st_rc);
        });
    }

    // Guia de Corte
    {
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        ui.on_guide_toggled(move |_| {
            let Some(ui) = weak_ui.upgrade() else { return };
            let st = st_rc.borrow();
            render_current_preview_frame(&ui, &st);
        });
    }

    // Seek na timeline
    {
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        ui.on_preview_seek(move |ratio| {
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

    // Pular para corte anterior
    {
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        ui.on_preview_prev_cut(move || {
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

    // Pular para próximo corte
    {
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        ui.on_preview_next_cut(move || {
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
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        let p_busy = Arc::clone(&preview_busy);
        ui.on_preview_recalculate(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            trigger_preview_refresh(&ui, &st_rc, &p_busy, true);
        });
    }

    // Play / Pause sincronizado por relógio real
    {
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        ui.on_preview_toggle_play(move || {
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

    // Exportação em thread separada
    {
        let weak_ui = ui.as_weak();
        let st_rc = Rc::clone(&state);
        let e_busy = Arc::clone(&export_busy);
        ui.on_start_export(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let input_path = ui.get_input_path().to_string().trim().to_string();
            let mut output_path = ui.get_output_path().to_string().trim().to_string();

            if input_path.is_empty() || !Path::new(&input_path).is_file() {
                ui.set_status_error(true);
                ui.set_status_text("Selecione um vídeo original válido.".into());
                return;
            }
            if output_path.is_empty() {
                ui.set_status_error(true);
                ui.set_status_text("Defina onde salvar o vídeo final.".into());
                return;
            }
            if !output_path.to_lowercase().ends_with(".mp4") {
                output_path.push_str(".mp4");
                ui.set_output_path(output_path.clone().into());
            }

            if let (Ok(in_can), Ok(out_can)) = (
                Path::new(&input_path).canonicalize(),
                Path::new(&output_path).canonicalize(),
            ) {
                if in_can == out_can {
                    ui.set_status_error(true);
                    ui.set_status_text(
                        "O arquivo de destino não pode sobrescrever o vídeo original.".into(),
                    );
                    return;
                }
            }

            if e_busy.swap(true, Ordering::SeqCst) {
                return;
            }

            let (zoom_scale, min_interval) = {
                let st = st_rc.borrow();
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
            ui.set_status_error(false);
            ui.set_progress(0.0);
            ui.set_progress_text("0%".into());
            ui.set_status_text("Analisando pausas na fala...".into());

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
                        if let Some(ui) = weak_msg.upgrade() {
                            ui.set_progress(0.05);
                            ui.set_progress_text("5%".into());
                            ui.set_status_text("Rastreando rosto e calculando cortes...".into());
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

                    render_zoomed_video(
                        &input_path,
                        &output_path,
                        &meta,
                        &keyframes,
                        max_dur_arg,
                        |pct| {
                            let weak_p = weak_cb.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = weak_p.upgrade() {
                                    ui.set_progress(pct as f32 / 100.0);
                                    ui.set_progress_text(format!("{pct}%").into());
                                    ui.set_status_text(
                                        if (97..100).contains(&pct) {
                                            "Finalizando áudio e compressão H.264..."
                                        } else {
                                            "Renderizando vídeo com zoom..."
                                        }
                                        .into(),
                                    );
                                }
                            });
                        },
                    )
                })();

                busy_flag.store(false, Ordering::SeqCst);

                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak_cb.upgrade() else { return };
                    ui.set_is_exporting(false);
                    match res {
                        Ok(()) => {
                            ui.set_status_error(false);
                            ui.set_progress(1.0);
                            ui.set_progress_text("100%".into());
                            ui.set_status_text("Concluído! Vídeo exportado com sucesso.".into());
                        }
                        Err(err) => {
                            ui.set_status_error(true);
                            ui.set_status_text(format!("Erro: {err}").into());
                        }
                    }
                });
            });
        });
    }

    ui.run()
}

fn state_mark_dirty(st_rc: &Rc<RefCell<AppState>>) {
    st_rc.borrow_mut().needs_reanalysis = true;
}
