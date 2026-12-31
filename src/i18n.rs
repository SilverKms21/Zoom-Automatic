use crate::core::timeline_export::ExportFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    PtBr,
    En,
    Es,
}

impl Lang {
    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::En,
            2 => Self::Es,
            _ => Self::PtBr,
        }
    }

    pub fn dialog_pick_video(self) -> &'static str {
        match self {
            Self::PtBr => "Selecione o vídeo original",
            Self::En => "Select the original video",
            Self::Es => "Selecciona el video original",
        }
    }

    pub fn dialog_save_output(self, format: ExportFormat) -> &'static str {
        match (self, format) {
            (Self::PtBr, ExportFormat::Mp4) => "Escolha onde salvar o vídeo final",
            (Self::En, ExportFormat::Mp4) => "Choose where to save the final video",
            (Self::Es, ExportFormat::Mp4) => "Elige dónde guardar el video final",
            (Self::PtBr, _) => "Escolha onde salvar a timeline",
            (Self::En, _) => "Choose where to save the timeline",
            (Self::Es, _) => "Elige dónde guardar la línea de tiempo",
        }
    }

    pub fn filter_videos(self) -> &'static str {
        match self {
            Self::PtBr => "Arquivos de Vídeo",
            Self::En => "Video Files",
            Self::Es => "Archivos de video",
        }
    }

    pub fn filter_output(self, format: ExportFormat) -> &'static str {
        match (self, format) {
            (Self::PtBr, ExportFormat::Mp4) => "Vídeo MP4",
            (Self::En, ExportFormat::Mp4) => "MP4 Video",
            (Self::Es, ExportFormat::Mp4) => "Video MP4",
            (Self::PtBr, ExportFormat::Fcpxml) => "Timeline FCPXML",
            (Self::En, ExportFormat::Fcpxml) => "FCPXML Timeline",
            (Self::Es, ExportFormat::Fcpxml) => "Línea de tiempo FCPXML",
            (Self::PtBr, ExportFormat::Xml) => "Timeline XML (XMEML)",
            (Self::En, ExportFormat::Xml) => "XML Timeline (XMEML)",
            (Self::Es, ExportFormat::Xml) => "Línea de tiempo XML (XMEML)",
            (Self::PtBr, ExportFormat::Otio) => "Timeline OpenTimelineIO",
            (Self::En, ExportFormat::Otio) => "OpenTimelineIO Timeline",
            (Self::Es, ExportFormat::Otio) => "Línea de tiempo OpenTimelineIO",
        }
    }

    pub fn status_select_video(self) -> &'static str {
        match self {
            Self::PtBr => "Selecione o vídeo original para começar.",
            Self::En => "Select an original video to get started.",
            Self::Es => "Selecciona un video original para empezar.",
        }
    }

    pub fn status_video_loaded(self) -> &'static str {
        match self {
            Self::PtBr => "Vídeo carregado. Abra a prévia de 30s ou exporte.",
            Self::En => "Video loaded. Open the 30s preview or export.",
            Self::Es => "Video cargado. Abre la vista previa de 30s o exporta.",
        }
    }

    pub fn status_invalid_input(self) -> &'static str {
        match self {
            Self::PtBr => "Selecione um vídeo original válido.",
            Self::En => "Select a valid original video file.",
            Self::Es => "Selecciona un archivo de video original válido.",
        }
    }

    pub fn status_invalid_output(self) -> &'static str {
        match self {
            Self::PtBr => "Defina onde salvar o arquivo final.",
            Self::En => "Choose a destination path for the output file.",
            Self::Es => "Define dónde guardar el archivo final.",
        }
    }

    pub fn status_same_path(self) -> &'static str {
        match self {
            Self::PtBr => "O destino não pode sobrescrever o vídeo original.",
            Self::En => "The destination cannot overwrite the original video.",
            Self::Es => "El destino no puede sobrescribir el video original.",
        }
    }

    pub fn status_analyzing_audio(self) -> &'static str {
        match self {
            Self::PtBr => "Analisando pausas na fala...",
            Self::En => "Analyzing speech pauses...",
            Self::Es => "Analizando pausas del habla...",
        }
    }

    pub fn status_tracking_face(self) -> &'static str {
        match self {
            Self::PtBr => "Rastreando rosto e calculando cortes...",
            Self::En => "Tracking face and computing cuts...",
            Self::Es => "Rastreando rostro y calculando cortes...",
        }
    }

    pub fn status_rendering(self) -> &'static str {
        match self {
            Self::PtBr => "Renderizando vídeo com zoom...",
            Self::En => "Rendering zoomed video...",
            Self::Es => "Renderizando video con zoom...",
        }
    }

    pub fn status_finalizing(self) -> &'static str {
        match self {
            Self::PtBr => "Finalizando áudio e compressão H.264...",
            Self::En => "Finalizing audio and H.264 encoding...",
            Self::Es => "Finalizando audio y compresión H.264...",
        }
    }

    pub fn status_exporting_timeline(self) -> &'static str {
        match self {
            Self::PtBr => "Gerando arquivo de timeline...",
            Self::En => "Generating timeline file...",
            Self::Es => "Generando archivo de línea de tiempo...",
        }
    }

    pub fn status_done(self) -> &'static str {
        match self {
            Self::PtBr => "Concluído! Vídeo exportado com sucesso.",
            Self::En => "Done! Video exported successfully.",
            Self::Es => "¡Listo! Video exportado correctamente.",
        }
    }

    pub fn status_done_timeline(self) -> &'static str {
        match self {
            Self::PtBr => "Concluído! Timeline exportada com sucesso.",
            Self::En => "Done! Timeline exported successfully.",
            Self::Es => "¡Listo! Línea de tiempo exportada correctamente.",
        }
    }

    pub fn status_error(self, err: &str) -> String {
        match self {
            Self::PtBr => format!("Erro: {err}"),
            Self::En => format!("Error: {err}"),
            Self::Es => format!("Error: {err}"),
        }
    }

    pub fn preview_no_video(self) -> &'static str {
        match self {
            Self::PtBr => "Nenhum vídeo selecionado. Escolha um arquivo na aba Configurar.",
            Self::En => "No video selected. Choose a file in the Configure tab.",
            Self::Es => "Ningún video seleccionado. Elige un archivo en la pestaña Configurar.",
        }
    }

    pub fn preview_building_cache(self) -> &'static str {
        match self {
            Self::PtBr => "Preparando cache rápido de 30s e analisando cortes...",
            Self::En => "Building fast 30s cache and analyzing cuts...",
            Self::Es => "Preparando caché rápida de 30s y analizando cortes...",
        }
    }

    pub fn preview_recalculating(self) -> &'static str {
        match self {
            Self::PtBr => "Recalculando pontos de zoom...",
            Self::En => "Recalculating zoom points...",
            Self::Es => "Recalculando puntos de zoom...",
        }
    }

    pub fn preview_error(self, err: &str) -> String {
        match self {
            Self::PtBr => format!("Erro ao gerar prévia:\n{err}"),
            Self::En => format!("Preview error:\n{err}"),
            Self::Es => format!("Error en la vista previa:\n{err}"),
        }
    }

    pub fn preview_hint_default(self) -> &'static str {
        match self {
            Self::PtBr => "A prévia carrega os primeiros 30s em cache para reprodução fluida.",
            Self::En => "Preview caches the first 30s in memory for smooth playback.",
            Self::Es => "La vista previa guarda los primeros 30s en caché para una reproducción fluida.",
        }
    }

    pub fn preview_hint_ready(
        self,
        count: usize,
        duration: f64,
        proxy_w: u32,
        proxy_h: u32,
        missing_model: bool,
    ) -> String {
        let note = if missing_model {
            match self {
                Self::PtBr => " • Modelo facial ausente (usando centro superior)",
                Self::En => " • Face model missing (using upper-center fallback)",
                Self::Es => " • Modelo facial ausente (usando centro superior)",
            }
        } else {
            ""
        };
        match self {
            Self::PtBr => {
                format!("{count} cortes em {duration:.1}s (cache: {proxy_w}x{proxy_h}){note}")
            }
            Self::En => {
                format!("{count} cuts in {duration:.1}s (cache: {proxy_w}x{proxy_h}){note}")
            }
            Self::Es => {
                format!("{count} cortes en {duration:.1}s (caché: {proxy_w}x{proxy_h}){note}")
            }
        }
    }

    pub fn badge_zoom_active(self, scale: f64) -> String {
        match self {
            Self::PtBr => format!("{scale:.2}x • Zoom Ativo"),
            Self::En => format!("{scale:.2}x • Zoom Active"),
            Self::Es => format!("{scale:.2}x • Zoom activo"),
        }
    }

    pub fn badge_wide(self) -> &'static str {
        match self {
            Self::PtBr => "1.00x • Plano Aberto",
            Self::En => "1.00x • Wide Shot",
            Self::Es => "1.00x • Plano abierto",
        }
    }

    pub fn badge_clip_partial(self, total_formatted: &str) -> String {
        match self {
            Self::PtBr => format!("Prévia 30s de {total_formatted}"),
            Self::En => format!("30s preview of {total_formatted}"),
            Self::Es => format!("Vista 30s de {total_formatted}"),
        }
    }

    pub fn badge_clip_full(self) -> &'static str {
        match self {
            Self::PtBr => "Vídeo completo",
            Self::En => "Full video",
            Self::Es => "Video completo",
        }
    }
}
