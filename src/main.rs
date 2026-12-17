use anyhow::{bail, Context, Result};
use clap::Parser;
use printpdf::{
    BuiltinFont, Image, ImageTransform, Mm, PdfDocument, PdfDocumentReference, PdfLayerIndex,
    PdfPageIndex,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(name = "report_pdf_renderer")]
struct Cli {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    output: PathBuf,
}

#[derive(Debug, Deserialize, Clone)]
struct LayoutConfig {
    page_width_mm: Option<f64>,
    page_height_mm: Option<f64>,
    margin_left_mm: Option<f64>,
    margin_right_mm: Option<f64>,
    margin_top_mm: Option<f64>,
    margin_bottom_mm: Option<f64>,
    line_height_mm: Option<f64>,
    paragraph_spacing_mm: Option<f64>,
    section_spacing_mm: Option<f64>,
    image_spacing_mm: Option<f64>,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            page_width_mm: Some(210.0),
            page_height_mm: Some(297.0),
            margin_left_mm: Some(18.0),
            margin_right_mm: Some(18.0),
            margin_top_mm: Some(18.0),
            margin_bottom_mm: Some(18.0),
            line_height_mm: Some(5.2),
            paragraph_spacing_mm: Some(3.0),
            section_spacing_mm: Some(6.0),
            image_spacing_mm: Some(4.0),
        }
    }
}

#[derive(Debug, Deserialize, Clone, Default)]
struct HeaderData {
    center_name: Option<String>,
    patient_label: Option<String>,
    examination_date: Option<String>,
    report_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RenderPayload {
    title: String,
    subtitle: Option<String>,
    header: Option<HeaderData>,
    layout: Option<LayoutConfig>,
    assets_root: Option<String>,
    blocks: Vec<Block>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    Heading {
        text: String,
        level: Option<u8>,
    },
    Paragraph {
        text: String,
    },
    Spacer {
        height_mm: Option<f64>,
    },
    SentenceGroup {
        section_title: Option<String>,
        variables: Option<BTreeMap<String, String>>,
        sentences: Vec<SentenceTemplate>,
    },
    Image {
        image_path: String,
        caption: Option<String>,
        width_mm: Option<f64>,
        height_mm: Option<f64>,
    },
    ImageGrid {
        title: Option<String>,
        columns: Option<usize>,
        cell_width_mm: Option<f64>,
        cell_height_mm: Option<f64>,
        image_paths: Vec<String>,
        captions: Option<Vec<String>>,
    },
}

#[derive(Debug, Deserialize)]
struct SentenceTemplate {
    template: String,
    enabled: Option<bool>,
    variables: Option<BTreeMap<String, String>>,
}

struct Renderer {
    doc: PdfDocumentReference,
    page: PdfPageIndex,
    layer: PdfLayerIndex,
    font_regular: printpdf::IndirectFontRef,
    font_bold: printpdf::IndirectFontRef,
    page_width_mm: f64,
    page_height_mm: f64,
    margin_left_mm: f64,
    margin_right_mm: f64,
    margin_top_mm: f64,
    margin_bottom_mm: f64,
    line_height_mm: f64,
    paragraph_spacing_mm: f64,
    section_spacing_mm: f64,
    image_spacing_mm: f64,
    cursor_y_mm: f64,
    assets_root: Option<PathBuf>,
}

/// Largest page side that PDF viewers accept: 14,400 pt (ISO 32000-1, Annex C).
const MAX_PAGE_SIDE_MM: f64 = 5080.0;

/// Smallest width or height accepted for an image, a grid cell or a page.
const MIN_SIZE_MM: f64 = 0.1;

/// Font size of image and grid captions.
const CAPTION_FONT_PT: f64 = 9.0;
const GRID_CAPTION_FONT_PT: f64 = 8.0;

/// Checks one layout length. Every accepted value fits in a finite `f32`,
/// so the conversion in `mm` cannot produce infinity.
fn check_layout_mm(name: &str, value: f64, min: f64) -> Result<f64> {
    if value.is_finite() && (min..=MAX_PAGE_SIDE_MM).contains(&value) {
        Ok(value)
    } else {
        bail!("layout.{name} must be between {min} and {MAX_PAGE_SIDE_MM} mm, got {value:?}")
    }
}

/// Returns a block's optional length if it is usable, otherwise `None`, so
/// that the caller falls back to its default and the rest of the PDF renders.
fn usable_block_mm(field: &str, value: Option<f64>, min: f64, max: f64) -> Option<f64> {
    match value {
        Some(v) if v.is_finite() && v >= min && v <= max => Some(v),
        Some(v) => {
            eprintln!("warning: ignoring {field} = {v:?}: must be between {min} and {max} mm");
            None
        }
        None => None,
    }
}

/// Text shown in the PDF when an image cannot be loaded. It names only the
/// file, so that server paths and OS error messages stay out of the report.
fn missing_image_placeholder(raw_path: &str) -> String {
    let name = Path::new(raw_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.is_empty() {
        "[image missing]".to_string()
    } else {
        format!("[image missing: {name}]")
    }
}

/// Rough number of Helvetica characters that fit in `width_mm`.
fn chars_for_width(width_mm: f64, font_size_pt: f64) -> usize {
    let avg_char_mm = (font_size_pt * 0.352_778_f64) * 0.48;
    let chars = (width_mm / avg_char_mm).floor();
    if chars.is_finite() && chars > 0.0 {
        chars as usize
    } else {
        0
    }
}

/// Shortens `text` with a trailing "..." so that it fits in `width_mm`.
fn fit_to_width(text: &str, width_mm: f64, font_size_pt: f64) -> String {
    let max_chars = chars_for_width(width_mm, font_size_pt);
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    if max_chars <= 3 {
        return ".".repeat(max_chars);
    }
    let kept: String = text.chars().take(max_chars - 3).collect();
    format!("{}...", kept.trim_end())
}

fn mm(value: f64) -> Mm {
    Mm(value as f32)
}

fn pdf_f32(value: f64) -> f32 {
    value as f32
}

impl Renderer {
    fn new(title: &str, layout: LayoutConfig, assets_root: Option<PathBuf>) -> Result<Self> {
        let page_width_mm = layout.page_width_mm.unwrap_or(210.0);
        let page_height_mm = layout.page_height_mm.unwrap_or(297.0);
        let margin_left_mm = layout.margin_left_mm.unwrap_or(18.0);
        let margin_right_mm = layout.margin_right_mm.unwrap_or(18.0);
        let margin_top_mm = layout.margin_top_mm.unwrap_or(18.0);
        let margin_bottom_mm = layout.margin_bottom_mm.unwrap_or(18.0);
        let line_height_mm = layout.line_height_mm.unwrap_or(5.2);
        let paragraph_spacing_mm = layout.paragraph_spacing_mm.unwrap_or(3.0);
        let section_spacing_mm = layout.section_spacing_mm.unwrap_or(6.0);
        let image_spacing_mm = layout.image_spacing_mm.unwrap_or(4.0);

        let page_width_mm = check_layout_mm("page_width_mm", page_width_mm, MIN_SIZE_MM)?;
        let page_height_mm = check_layout_mm("page_height_mm", page_height_mm, MIN_SIZE_MM)?;
        let margin_left_mm = check_layout_mm("margin_left_mm", margin_left_mm, 0.0)?;
        let margin_right_mm = check_layout_mm("margin_right_mm", margin_right_mm, 0.0)?;
        let margin_top_mm = check_layout_mm("margin_top_mm", margin_top_mm, 0.0)?;
        let margin_bottom_mm = check_layout_mm("margin_bottom_mm", margin_bottom_mm, 0.0)?;
        let line_height_mm = check_layout_mm("line_height_mm", line_height_mm, MIN_SIZE_MM)?;
        let paragraph_spacing_mm =
            check_layout_mm("paragraph_spacing_mm", paragraph_spacing_mm, 0.0)?;
        let section_spacing_mm = check_layout_mm("section_spacing_mm", section_spacing_mm, 0.0)?;
        let image_spacing_mm = check_layout_mm("image_spacing_mm", image_spacing_mm, 0.0)?;
        if margin_left_mm + margin_right_mm >= page_width_mm {
            bail!("layout: left and right margins leave no room on a {page_width_mm} mm wide page");
        }
        if margin_top_mm + margin_bottom_mm >= page_height_mm {
            bail!(
                "layout: top and bottom margins leave no room on a {page_height_mm} mm high page"
            );
        }

        let (doc, page, layer) =
            PdfDocument::new(title, mm(page_width_mm), mm(page_height_mm), "layer_1");
        let font_regular = doc.add_builtin_font(BuiltinFont::Helvetica)?;
        let font_bold = doc.add_builtin_font(BuiltinFont::HelveticaBold)?;

        Ok(Self {
            doc,
            page,
            layer,
            font_regular,
            font_bold,
            page_width_mm,
            page_height_mm,
            margin_left_mm,
            margin_right_mm,
            margin_top_mm,
            margin_bottom_mm,
            line_height_mm,
            paragraph_spacing_mm,
            section_spacing_mm,
            image_spacing_mm,
            cursor_y_mm: page_height_mm - margin_top_mm,
            assets_root,
        })
    }

    fn current_layer(&self) -> printpdf::PdfLayerReference {
        self.doc.get_page(self.page).get_layer(self.layer)
    }

    fn content_width_mm(&self) -> f64 {
        self.page_width_mm - self.margin_left_mm - self.margin_right_mm
    }

    fn ensure_vertical_space(&mut self, needed_mm: f64) {
        let limit_y = self.margin_bottom_mm;
        if self.cursor_y_mm - needed_mm < limit_y {
            let (page, layer) =
                self.doc
                    .add_page(mm(self.page_width_mm), mm(self.page_height_mm), "layer");
            self.page = page;
            self.layer = layer;
            self.cursor_y_mm = self.page_height_mm - self.margin_top_mm;
        }
    }

    fn draw_text_line(&mut self, text: &str, font_size_pt: f64, bold: bool) {
        self.ensure_vertical_space(self.line_height_mm);
        let layer = self.current_layer();
        let font = if bold {
            &self.font_bold
        } else {
            &self.font_regular
        };
        layer.use_text(
            text,
            pdf_f32(font_size_pt),
            mm(self.margin_left_mm),
            mm(self.cursor_y_mm),
            font,
        );
        self.cursor_y_mm -= self.line_height_mm;
    }

    fn estimate_chars_per_line(&self, font_size_pt: f64) -> usize {
        chars_for_width(self.content_width_mm(), font_size_pt).max(20)
    }

    fn wrap_text(&self, text: &str, font_size_pt: f64) -> Vec<String> {
        let max_chars = self.estimate_chars_per_line(font_size_pt);
        let mut out = Vec::new();
        for para in text.split('\n') {
            let words: Vec<&str> = para.split_whitespace().collect();
            if words.is_empty() {
                out.push(String::new());
                continue;
            }
            let mut line = String::new();
            for w in words {
                let candidate = if line.is_empty() {
                    w.to_string()
                } else {
                    format!("{} {}", line, w)
                };
                if candidate.chars().count() > max_chars && !line.is_empty() {
                    out.push(line);
                    line = w.to_string();
                } else {
                    line = candidate;
                }
            }
            if !line.is_empty() {
                out.push(line);
            }
        }
        out
    }

    fn paragraph_height_mm(&self, line_count: usize) -> f64 {
        (line_count as f64 * self.line_height_mm) + self.paragraph_spacing_mm
    }

    fn draw_paragraph(&mut self, text: &str, font_size_pt: f64) {
        let lines = self.wrap_text(text, font_size_pt);
        self.ensure_vertical_space(self.paragraph_height_mm(lines.len()));
        self.draw_lines(&lines, font_size_pt);
    }

    /// Draws lines that the caller has already made room for.
    fn draw_lines(&mut self, lines: &[String], font_size_pt: f64) {
        for line in lines {
            self.draw_text_line(line, font_size_pt, false);
        }
        self.cursor_y_mm -= self.paragraph_spacing_mm;
    }

    fn draw_heading(&mut self, text: &str, level: u8) {
        let font_size = match level {
            1 => 18.0,
            2 => 14.0,
            _ => 12.0,
        };
        self.ensure_vertical_space(self.section_spacing_mm + self.line_height_mm * 2.0);
        self.cursor_y_mm -= self.section_spacing_mm / 2.0;
        for line in self.wrap_text(text, font_size) {
            self.draw_text_line(&line, font_size, true);
        }
        self.cursor_y_mm -= self.section_spacing_mm / 2.0;
    }

    fn draw_spacer(&mut self, height_mm: f64) {
        self.ensure_vertical_space(height_mm);
        self.cursor_y_mm -= height_mm;
    }

    fn resolve_image_path(&self, raw_path: &str) -> PathBuf {
        let p = Path::new(raw_path);
        if p.is_absolute() {
            return p.to_path_buf();
        }
        if let Some(root) = &self.assets_root {
            return root.join(p);
        }
        p.to_path_buf()
    }

    fn draw_image_block(
        &mut self,
        image_path: &str,
        caption: Option<&str>,
        width_mm: Option<f64>,
        height_mm: Option<f64>,
    ) {
        let resolved = self.resolve_image_path(image_path);
        let dyn_img = match image::open(&resolved) {
            Ok(img) => img,
            Err(err) => {
                eprintln!("warning: cannot load image {}: {err}", resolved.display());
                self.draw_paragraph(&missing_image_placeholder(image_path), CAPTION_FONT_PT);
                return;
            }
        };

        let (img_w_px, img_h_px) = (dyn_img.width() as f64, dyn_img.height() as f64);
        if img_w_px <= 0.0 || img_h_px <= 0.0 {
            self.draw_paragraph("[invalid image dimensions]", 9.0);
            return;
        }

        let width_mm = usable_block_mm("image.width_mm", width_mm, MIN_SIZE_MM, self.page_width_mm);
        let height_mm = usable_block_mm(
            "image.height_mm",
            height_mm,
            MIN_SIZE_MM,
            self.page_height_mm,
        );
        let target_w = width_mm.unwrap_or(self.content_width_mm().min(120.0));
        let target_h = height_mm.unwrap_or(target_w * (img_h_px / img_w_px));
        // Reserve room for the whole wrapped caption, so that a page break
        // cannot separate it from its image.
        let caption_lines = caption
            .map(|c| self.wrap_text(c, CAPTION_FONT_PT))
            .unwrap_or_default();
        let caption_h = if caption.is_some() {
            self.paragraph_height_mm(caption_lines.len())
        } else {
            0.0
        };
        self.ensure_vertical_space(target_h + self.image_spacing_mm + caption_h);

        let image = Image::from_dynamic_image(&dyn_img);
        let layer = self.current_layer();

        let dpi = 300.0;
        let img_w_mm_native = img_w_px * 25.4 / dpi;
        let img_h_mm_native = img_h_px * 25.4 / dpi;
        let scale_x = if img_w_mm_native > 0.0 {
            target_w / img_w_mm_native
        } else {
            1.0
        };
        let scale_y = if img_h_mm_native > 0.0 {
            target_h / img_h_mm_native
        } else {
            1.0
        };

        image.add_to_layer(
            layer.clone(),
            ImageTransform {
                translate_x: Some(mm(self.margin_left_mm)),
                translate_y: Some(mm(self.cursor_y_mm - target_h)),
                rotate: None,
                scale_x: Some(pdf_f32(scale_x)),
                scale_y: Some(pdf_f32(scale_y)),
                dpi: Some(pdf_f32(dpi)),
            },
        );

        self.cursor_y_mm -= target_h + self.image_spacing_mm;
        if caption.is_some() {
            self.draw_lines(&caption_lines, CAPTION_FONT_PT);
        }
    }

    /// Cell width and column gap for a grid row. The whole row, gaps
    /// included, always fits in the content width: a requested cell width
    /// that would overflow is ignored, and with very many columns the gaps
    /// are dropped.
    fn grid_cell_width_and_gap(&self, cols: usize, requested_mm: Option<f64>) -> (f64, f64) {
        let content = self.content_width_mm();
        let mut gap = self.image_spacing_mm;
        if gap * (cols - 1) as f64 + MIN_SIZE_MM * cols as f64 > content {
            gap = 0.0;
        }
        let total_gap = gap * (cols - 1) as f64;
        let fitted = (content - total_gap) / cols as f64;
        let requested = usable_block_mm(
            "image_grid.cell_width_mm",
            requested_mm,
            MIN_SIZE_MM,
            content,
        );
        match requested {
            Some(w) if w * cols as f64 + total_gap <= content + 1e-9 => (w, gap),
            Some(w) => {
                eprintln!(
                    "warning: ignoring image_grid.cell_width_mm = {w:?}: {cols} columns do not fit in {content:?} mm"
                );
                (fitted, gap)
            }
            None => (fitted, gap),
        }
    }

    fn draw_image_grid(
        &mut self,
        title: Option<&str>,
        columns: usize,
        cell_width_mm: Option<f64>,
        cell_height_mm: Option<f64>,
        image_paths: &[String],
        captions: Option<&[String]>,
    ) {
        if let Some(t) = title {
            self.draw_heading(t, 3);
        }
        let cols = columns.max(1);
        let (w, gap) = self.grid_cell_width_and_gap(cols, cell_width_mm);
        let cell_height_mm = usable_block_mm(
            "image_grid.cell_height_mm",
            cell_height_mm,
            MIN_SIZE_MM,
            self.page_height_mm,
        );
        let h = cell_height_mm.unwrap_or(w * 0.75);

        for (idx, img_path) in image_paths.iter().enumerate() {
            let col = idx % cols;
            if col == 0 {
                // new row
                let row_space = h + self.line_height_mm + self.image_spacing_mm * 2.0;
                self.ensure_vertical_space(row_space);
            }

            let x = self.margin_left_mm + (col as f64) * (w + gap);
            let y_top = self.cursor_y_mm;
            let resolved = self.resolve_image_path(img_path);
            let dyn_img = match image::open(&resolved) {
                Ok(img) => img,
                Err(err) => {
                    eprintln!("warning: cannot load image {}: {err}", resolved.display());
                    let layer = self.current_layer();
                    layer.use_text(
                        "[img missing]",
                        8.0,
                        mm(x),
                        mm(y_top - 4.0),
                        &self.font_regular,
                    );
                    if col == cols - 1 || idx == image_paths.len() - 1 {
                        self.cursor_y_mm -= h + self.line_height_mm + self.image_spacing_mm;
                    }
                    continue;
                }
            };

            let image = Image::from_dynamic_image(&dyn_img);
            let img_w_px = dyn_img.width() as f64;
            let img_h_px = dyn_img.height() as f64;
            let dpi = 300.0;
            let native_w_mm = img_w_px * 25.4 / dpi;
            let native_h_mm = img_h_px * 25.4 / dpi;
            let scale_x = if native_w_mm > 0.0 {
                w / native_w_mm
            } else {
                1.0
            };
            let scale_y = if native_h_mm > 0.0 {
                h / native_h_mm
            } else {
                1.0
            };

            image.add_to_layer(
                self.current_layer(),
                ImageTransform {
                    translate_x: Some(mm(x)),
                    translate_y: Some(mm(y_top - h)),
                    rotate: None,
                    scale_x: Some(pdf_f32(scale_x)),
                    scale_y: Some(pdf_f32(scale_y)),
                    dpi: Some(pdf_f32(dpi)),
                },
            );

            if let Some(caps) = captions {
                if let Some(cap) = caps.get(idx) {
                    self.current_layer().use_text(
                        fit_to_width(cap, w, GRID_CAPTION_FONT_PT),
                        pdf_f32(GRID_CAPTION_FONT_PT),
                        mm(x),
                        mm(y_top - h - 3.0),
                        &self.font_regular,
                    );
                }
            }

            if col == cols - 1 || idx == image_paths.len() - 1 {
                self.cursor_y_mm -= h + self.line_height_mm + self.image_spacing_mm;
            }
        }
        self.cursor_y_mm -= self.image_spacing_mm;
    }

    fn render_header(&mut self, payload: &RenderPayload) {
        self.draw_heading(&payload.title, 1);
        if let Some(sub) = &payload.subtitle {
            self.draw_paragraph(sub, 10.0);
        }
        if let Some(h) = &payload.header {
            let mut meta_lines = Vec::new();
            if let Some(v) = &h.center_name {
                meta_lines.push(format!("Center: {}", v));
            }
            if let Some(v) = &h.patient_label {
                meta_lines.push(format!("Patient: {}", v));
            }
            if let Some(v) = &h.examination_date {
                meta_lines.push(format!("Examination date: {}", v));
            }
            if let Some(v) = &h.report_version {
                meta_lines.push(format!("Version: {}", v));
            }
            if !meta_lines.is_empty() {
                self.draw_paragraph(&meta_lines.join(" | "), 9.0);
            }
        }
        self.draw_spacer(self.section_spacing_mm);
    }

    fn render_block(&mut self, block: Block) {
        match block {
            Block::Heading { text, level } => self.draw_heading(&text, level.unwrap_or(2)),
            Block::Paragraph { text } => self.draw_paragraph(&text, 11.0),
            Block::Spacer { height_mm } => {
                let height_mm =
                    usable_block_mm("spacer.height_mm", height_mm, 0.0, self.page_height_mm);
                self.draw_spacer(height_mm.unwrap_or(self.paragraph_spacing_mm))
            }
            Block::SentenceGroup {
                section_title,
                variables,
                sentences,
            } => {
                if let Some(t) = section_title {
                    self.draw_heading(&t, 2);
                }
                let base = variables.unwrap_or_default();
                let mut rendered_lines = Vec::new();
                for sentence in sentences {
                    if sentence.enabled == Some(false) {
                        continue;
                    }
                    let mut vars = base.clone();
                    if let Some(extra) = sentence.variables {
                        for (k, v) in extra {
                            vars.insert(k, v);
                        }
                    }
                    let rendered = render_template_sentence(&sentence.template, &vars);
                    if !rendered.trim().is_empty() {
                        rendered_lines.push(rendered);
                    }
                }
                self.draw_paragraph(&rendered_lines.join("\n"), 11.0);
            }
            Block::Image {
                image_path,
                caption,
                width_mm,
                height_mm,
            } => self.draw_image_block(&image_path, caption.as_deref(), width_mm, height_mm),
            Block::ImageGrid {
                title,
                columns,
                cell_width_mm,
                cell_height_mm,
                image_paths,
                captions,
            } => self.draw_image_grid(
                title.as_deref(),
                columns.unwrap_or(3),
                cell_width_mm,
                cell_height_mm,
                &image_paths,
                captions.as_deref(),
            ),
        }
    }

    fn save(self, out_path: &Path) -> Result<()> {
        let file = fs::File::create(out_path)
            .with_context(|| format!("create output file {}", out_path.display()))?;
        let mut writer = BufWriter::new(file);
        self.doc.save(&mut writer)?;
        writer
            .flush()
            .with_context(|| format!("flush output file {}", out_path.display()))?;
        Ok(())
    }
}

fn render_template_sentence(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(end) = template[i + 1..].find('}') {
                let key = &template[i + 1..i + 1 + end];
                if let Some(val) = vars.get(key) {
                    out.push_str(val);
                }
                i += end + 2;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let raw = fs::read_to_string(&cli.input)
        .with_context(|| format!("read input {}", cli.input.display()))?;
    let payload: RenderPayload = serde_json::from_str(&raw)
        .with_context(|| format!("parse json {}", cli.input.display()))?;

    let layout = payload.layout.clone().unwrap_or_default();
    let assets_root = payload.assets_root.as_ref().map(PathBuf::from);

    let mut renderer = Renderer::new(&payload.title, layout, assets_root)?;
    renderer.render_header(&payload);
    for block in payload.blocks {
        renderer.render_block(block);
    }
    renderer.save(&cli.output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout_with(f: impl FnOnce(&mut LayoutConfig)) -> LayoutConfig {
        let mut layout = LayoutConfig::default();
        f(&mut layout);
        layout
    }

    #[test]
    fn default_layout_is_accepted() {
        assert!(Renderer::new("t", LayoutConfig::default(), None).is_ok());
    }

    #[test]
    fn page_size_beyond_f32_is_rejected() {
        let layout = layout_with(|l| l.page_width_mm = Some(1e300));
        let err = Renderer::new("t", layout, None).err().expect("must fail");
        assert!(err.to_string().contains("page_width_mm"), "{err}");
    }

    #[test]
    fn page_size_beyond_pdf_limit_is_rejected() {
        let layout = layout_with(|l| l.page_height_mm = Some(MAX_PAGE_SIDE_MM + 1.0));
        assert!(Renderer::new("t", layout, None).is_err());
    }

    #[test]
    fn negative_and_overlapping_margins_are_rejected() {
        let negative = layout_with(|l| l.margin_top_mm = Some(-1.0));
        assert!(Renderer::new("t", negative, None).is_err());
        let overlapping = layout_with(|l| {
            l.margin_left_mm = Some(105.0);
            l.margin_right_mm = Some(105.0);
        });
        assert!(Renderer::new("t", overlapping, None).is_err());
    }

    #[test]
    fn oversized_block_lengths_fall_back_to_defaults() {
        assert_eq!(usable_block_mm("x", Some(1e300), 0.1, 210.0), None);
        assert_eq!(usable_block_mm("x", Some(-5.0), 0.0, 210.0), None);
        assert_eq!(usable_block_mm("x", Some(50.0), 0.1, 210.0), Some(50.0));
        assert_eq!(usable_block_mm("x", None, 0.1, 210.0), None);
    }

    #[test]
    fn grid_rows_always_fit_the_content_width() {
        let r = Renderer::new("t", LayoutConfig::default(), None).unwrap();
        let content = r.content_width_mm();
        let row = |cols: usize, (w, gap): (f64, f64)| w * cols as f64 + gap * (cols - 1) as f64;

        // Each 100 mm cell fits the page, but three of them do not.
        let sized = r.grid_cell_width_and_gap(3, Some(100.0));
        assert!(row(3, sized) <= content + 1e-9, "{sized:?}");
        // A width that fits is kept.
        assert_eq!(r.grid_cell_width_and_gap(3, Some(40.0)).0, 40.0);
        // So many columns that the gaps alone would overflow.
        let many = r.grid_cell_width_and_gap(200, None);
        assert!(many.0 > 0.0 && row(200, many) <= content + 1e-9, "{many:?}");
    }

    #[test]
    fn missing_image_placeholder_hides_directories() {
        let text = missing_image_placeholder("/srv/secret/patients/42/frame.png");
        assert_eq!(text, "[image missing: frame.png]");
        assert_eq!(missing_image_placeholder(""), "[image missing]");
    }

    #[test]
    fn grid_captions_are_shortened_to_the_cell_width() {
        let width_mm = 40.0;
        let max_chars = chars_for_width(width_mm, GRID_CAPTION_FONT_PT);
        let long = "a very long caption that cannot possibly fit into one narrow grid cell";
        let fitted = fit_to_width(long, width_mm, GRID_CAPTION_FONT_PT);
        assert!(fitted.chars().count() <= max_chars, "{fitted}");
        assert!(fitted.ends_with("..."));
        assert_eq!(
            fit_to_width("short", width_mm, GRID_CAPTION_FONT_PT),
            "short"
        );
    }

    #[test]
    fn image_and_wrapped_caption_move_to_the_next_page_together() {
        let dir = std::env::temp_dir().join(format!("report-renderer-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        image::RgbImage::new(10, 10)
            .save(dir.join("square.png"))
            .unwrap();

        let mut r = Renderer::new("t", LayoutConfig::default(), Some(dir.clone())).unwrap();
        let caption = "word ".repeat(80);
        let caption_lines = r.wrap_text(&caption, CAPTION_FONT_PT).len();
        assert!(caption_lines > 1);
        let (w, h) = (50.0, 50.0);
        let block_h = h + r.image_spacing_mm + r.paragraph_height_mm(caption_lines);

        // Room for the image and one caption line, but not for the whole caption.
        r.cursor_y_mm = r.margin_bottom_mm + h + r.image_spacing_mm + r.line_height_mm * 1.5;
        let first_page = r.page;
        r.draw_image_block("square.png", Some(&caption), Some(w), Some(h));
        fs::remove_dir_all(&dir).ok();

        assert_ne!(r.page, first_page);
        let page_top = r.page_height_mm - r.margin_top_mm;
        assert!((r.cursor_y_mm - (page_top - block_h)).abs() < 1e-9);
    }
}
