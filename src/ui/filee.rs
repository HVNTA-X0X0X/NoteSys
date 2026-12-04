//! Native Rust File Converter for NoteSys.
//! Runs image transcoding (`image`), LZX compaction (`lzxc`), Markdown/Text -> HTML,
//! CSV -> JSON, and PDF text extraction (`lopdf`) 100% natively in Rust without external CLIs.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use super::theme::*;
use super::widgets::{context_card, status_pill};

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    CompactNsn,
    ImageToPng,
    ImageToJpeg,
    ImageToTiff,
    TextToHtml,
    CsvToJson,
    PdfToText,
}

use Operation::*;

impl Operation {
    const ALL: [Self; 7] = [
        CompactNsn,
        ImageToPng,
        ImageToJpeg,
        ImageToTiff,
        TextToHtml,
        CsvToJson,
        PdfToText,
    ];

    fn label(self) -> &'static str {
        match self {
            CompactNsn => "Compact NoteSys Archive (Native LZX)",
            ImageToPng => "Convert Image to PNG (Native Rust)",
            ImageToJpeg => "Convert Image to JPEG (Native Rust)",
            ImageToTiff => "Convert Image to TIFF (Native Rust)",
            TextToHtml => "Export Markdown / Text to HTML (Native Rust)",
            CsvToJson => "Convert CSV to JSON (Native Rust)",
            PdfToText => "Extract PDF Text (Native Rust)",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            CompactNsn => "notesysnote",
            ImageToPng => "png",
            ImageToJpeg => "jpg",
            ImageToTiff => "tiff",
            TextToHtml => "html",
            CsvToJson => "json",
            PdfToText => "txt",
        }
    }

    fn accepts(self, ext: &str) -> bool {
        match self {
            CompactNsn => ext == "notesysnote",
            ImageToPng => matches!(ext, "jpg" | "jpeg" | "tiff" | "tif" | "png"),
            ImageToJpeg => matches!(ext, "png" | "tiff" | "tif" | "jpg" | "jpeg"),
            ImageToTiff => matches!(ext, "png" | "jpg" | "jpeg"),
            TextToHtml => matches!(ext, "md" | "markdown" | "txt"),
            CsvToJson => matches!(ext, "csv" | "tsv"),
            PdfToText => ext == "pdf",
        }
    }
}

#[derive(Default)]
pub struct Filee {
    pub open: bool,
    input: Option<PathBuf>,
    choices: Vec<Operation>,
    job: Option<Receiver<Result<PathBuf, String>>>,
    status: String,
}

impl Filee {
    pub fn show(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.job {
            match job.try_recv() {
                Ok(result) => {
                    self.status = match result {
                        Ok(p) => format!("Saved {}", p.display()),
                        Err(e) => format!("Conversion failed: {e}"),
                    };
                    self.job = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.status = "Conversion stopped unexpectedly.".into();
                    self.job = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let mut open = self.open;
        super::sheets::show_native_sheet(ctx, "notesys_converter_sheet", "File Converter", &mut open, 560.0, |ui| {
            if self.job.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Converting natively in Rust…");
                });
                return;
            }
            ui.horizontal(|ui| {
                if ui.button("Choose Source File…").clicked()
                    && let Some(input) = rfd::FileDialog::new().pick_file()
                {
                    let ext = input.extension().and_then(OsStr::to_str).unwrap_or("").to_ascii_lowercase();
                    self.choices = Operation::ALL.into_iter().filter(|op| op.accepts(&ext)).collect();
                    self.input = Some(input);
                    self.status.clear();
                }
                status_pill(ui, "100% Native Rust · Offline", status_success_text());
            });
            ui.add_space(8.0);
            if let Some(source) = &self.input {
                context_card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong(source.file_name().unwrap_or_default().to_string_lossy());
                    ui.add_space(4.0);
                    if self.choices.is_empty() {
                        ui.label("No native conversion available for this file extension.");
                    }
                    for &op in &self.choices {
                        if ui.button(op.label()).clicked() {
                            let name = format!("{}-converted.{}", source.file_stem().unwrap_or_default().to_string_lossy(), op.extension());
                            if let Some(dest) = rfd::FileDialog::new().set_file_name(name).save_file() {
                                let (tx, rx) = mpsc::channel();
                                self.job = Some(rx);
                                let (source, ctx) = (source.clone(), ctx.clone());
                                std::thread::spawn(move || {
                                    let _ = tx.send(convert_native(op, &source, &dest).map(|()| dest));
                                    ctx.request_repaint();
                                });
                                break;
                            }
                        }
                    }
                });
            }
            if !self.status.is_empty() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(&self.status).color(text_secondary()));
            }
        });
        self.open = open;
    }
}

fn convert_native(op: Operation, source: &Path, dest: &Path) -> Result<(), String> {
    let io_err = |e: std::io::Error| e.to_string();
    match op {
        CompactNsn => {
            let note = crate::model::nsn::NsnArchive::parse(std::fs::read(source).map_err(io_err)?)?;
            note.compact(std::fs::File::create(dest).map_err(io_err)?)?;
        }
        ImageToPng | ImageToJpeg | ImageToTiff => {
            let img = image::open(source).map_err(|e| format!("Decode error: {e}"))?;
            let fmt = match op {
                ImageToPng => image::ImageFormat::Png,
                ImageToJpeg => image::ImageFormat::Jpeg,
                ImageToTiff => image::ImageFormat::Tiff,
                _ => unreachable!(),
            };
            img.save_with_format(dest, fmt).map_err(|e| format!("Encode error: {e}"))?;
        }
        TextToHtml => {
            let raw = std::fs::read_to_string(source).map_err(io_err)?;
            let mut body = String::with_capacity(raw.len() + 256);
            for line in raw.lines() {
                let esc = line.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                if let Some(h) = esc.strip_prefix("### ") {
                    body.push_str(&format!("<h3>{h}</h3>\n"));
                } else if let Some(h) = esc.strip_prefix("## ") {
                    body.push_str(&format!("<h2>{h}</h2>\n"));
                } else if let Some(h) = esc.strip_prefix("# ") {
                    body.push_str(&format!("<h1>{h}</h1>\n"));
                } else if esc.trim().is_empty() {
                    body.push_str("<br/>\n");
                } else {
                    body.push_str(&format!("<p>{esc}</p>\n"));
                }
            }
            let html = format!("<!doctype html><html><head><meta charset=\"utf-8\"><style>body{{font-family:system-ui,sans-serif;max-width:760px;margin:2rem auto;line-height:1.6;padding:0 1rem}}</style></head><body>\n{body}</body></html>");
            std::fs::write(dest, html).map_err(io_err)?;
        }
        CsvToJson => {
            let raw = std::fs::read_to_string(source).map_err(io_err)?;
            let delim = if source.extension().and_then(OsStr::to_str).is_some_and(|e| e.eq_ignore_ascii_case("tsv")) { '\t' } else { ',' };
            let mut lines = raw.lines();
            let headers: Vec<String> = lines.next().unwrap_or("").split(delim).map(|s| s.trim().trim_matches('"').to_string()).collect();
            let mut rows = Vec::new();
            for line in lines {
                if line.trim().is_empty() { continue; }
                let mut obj = serde_json::Map::new();
                for (i, val) in line.split(delim).enumerate() {
                    let key = headers.get(i).cloned().unwrap_or_else(|| format!("col_{i}"));
                    obj.insert(key, serde_json::Value::String(val.trim().trim_matches('"').to_string()));
                }
                rows.push(serde_json::Value::Object(obj));
            }
            let json = serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?;
            std::fs::write(dest, json).map_err(io_err)?;
        }
        PdfToText => {
            let doc = lopdf::Document::load(source).map_err(|e| format!("PDF load error: {e}"))?;
            let page_nums: Vec<u32> = doc.get_pages().keys().copied().collect();
            let text = doc.extract_text(&page_nums).map_err(|e| format!("PDF text error: {e}"))?;
            std::fs::write(dest, text).map_err(io_err)?;
        }
    }
    Ok(())
}
