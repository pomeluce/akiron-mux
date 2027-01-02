//! Structured rich document models parsed in-process in pure Rust (`#43`).
//!
//! Preserves real Word typography/tables/embedded images/page breaks, Excel cell styles/fills/
//! alignments/column widths/merged cells/formulas, and PowerPoint 16:9 positioned slide canvases
//! without invoking any external Office/PDF software.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceTextAlign
{
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDocMedia
{
    pub id: String,
    pub mime_type: String,
    pub base64_data: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceTextRun
{
    pub text: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub strikethrough: bool,
    #[serde(default)]
    pub code: bool,
    /// Font size in half-points or points × 10 (`font_size_x10`: e.g. `110` = `11.0pt`, `0` = inherit).
    #[serde(default)]
    pub font_size_x10: u16,
    /// 24-bit RGB color (`0xRRGGBB`), when explicitly styled.
    #[serde(default)]
    pub color_rgb: Option<u32>,
    /// 24-bit RGB highlight/shading color (`0xRRGGBB`).
    #[serde(default)]
    pub bg_rgb: Option<u32>,
    #[serde(default)]
    pub link_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceWordTableCell
{
    #[serde(default = "default_span")]
    pub col_span: u16,
    #[serde(default)]
    pub bg_rgb: Option<u32>,
    #[serde(default)]
    pub align: WorkspaceTextAlign,
    #[serde(default)]
    pub is_header: bool,
    #[serde(default)]
    pub paragraphs: Vec<Vec<WorkspaceTextRun>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceWordTableRow
{
    #[serde(default)]
    pub is_header: bool,
    #[serde(default)]
    pub cells: Vec<WorkspaceWordTableCell>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkspaceWordBlock
{
    Paragraph
    {
        #[serde(default)]
        align: WorkspaceTextAlign,
        #[serde(default)]
        heading_level: Option<u8>,
        #[serde(default)]
        indent_px: u16,
        #[serde(default)]
        list_marker: Option<String>,
        #[serde(default)]
        bg_rgb: Option<u32>,
        #[serde(default)]
        border_left_rgb: Option<u32>,
        #[serde(default)]
        space_before_px: u16,
        #[serde(default)]
        space_after_px: u16,
        #[serde(default)]
        runs: Vec<WorkspaceTextRun>,
    },
    Table
    {
        #[serde(default)]
        rows: Vec<WorkspaceWordTableRow>,
        /// Optional relative column weights summing to ~1000.
        #[serde(default)]
        col_weights: Vec<u16>,
    },
    Image
    {
        media_id: String,
        #[serde(default)]
        width_px: u16,
        #[serde(default)]
        height_px: u16,
        #[serde(default)]
        align: WorkspaceTextAlign,
    },
    HorizontalRule,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceWordPage
{
    pub page_number: u32,
    #[serde(default)]
    pub blocks: Vec<WorkspaceWordBlock>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceWordDoc
{
    #[serde(default)]
    pub landscape: bool,
    #[serde(default)]
    pub header_text: Option<String>,
    #[serde(default)]
    pub footer_text: Option<String>,
    #[serde(default)]
    pub pages: Vec<WorkspaceWordPage>,
    #[serde(default)]
    pub media: Vec<WorkspaceDocMedia>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSheetCell
{
    /// 0-based column index.
    pub col: u16,
    pub value: String,
    #[serde(default)]
    pub formula: Option<String>,
    #[serde(default = "default_span")]
    pub col_span: u16,
    #[serde(default = "default_span")]
    pub row_span: u16,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub font_size_x10: u16,
    #[serde(default)]
    pub color_rgb: Option<u32>,
    #[serde(default)]
    pub bg_rgb: Option<u32>,
    #[serde(default)]
    pub align: WorkspaceTextAlign,
    #[serde(default)]
    pub is_numeric: bool,
    #[serde(default)]
    pub wrap_text: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSheetRow
{
    /// 1-based Excel row index.
    pub row_num: u32,
    #[serde(default)]
    pub height_px: u16,
    #[serde(default)]
    pub cells: Vec<WorkspaceSheetCell>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSheet
{
    pub name: String,
    pub col_count: u16,
    #[serde(default)]
    pub col_widths_px: Vec<u16>,
    #[serde(default)]
    pub rows: Vec<WorkspaceSheetRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSpreadsheetDoc
{
    #[serde(default)]
    pub sheets: Vec<WorkspaceSheet>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSlideParagraph
{
    #[serde(default)]
    pub align: WorkspaceTextAlign,
    #[serde(default)]
    pub bullet: bool,
    #[serde(default)]
    pub level: u8,
    #[serde(default)]
    pub runs: Vec<WorkspaceTextRun>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkspaceSlideElement
{
    /// Positioned text/shape box (`x_bp`/`y_bp`/`w_bp`/`h_bp` in `0..=10000` basis points of slide size).
    TextBox
    {
        x_bp: u16,
        y_bp: u16,
        w_bp: u16,
        h_bp: u16,
        #[serde(default)]
        bg_rgb: Option<u32>,
        #[serde(default)]
        border_rgb: Option<u32>,
        #[serde(default)]
        is_title: bool,
        #[serde(default)]
        paragraphs: Vec<WorkspaceSlideParagraph>,
    },
    Image
    {
        x_bp: u16, y_bp: u16, w_bp: u16, h_bp: u16, media_id: String
    },
    Table
    {
        x_bp: u16,
        y_bp: u16,
        w_bp: u16,
        h_bp: u16,
        #[serde(default)]
        rows: Vec<WorkspaceWordTableRow>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSlide
{
    pub slide_number: u32,
    #[serde(default)]
    pub bg_rgb: Option<u32>,
    #[serde(default)]
    pub elements: Vec<WorkspaceSlideElement>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspacePresentationDoc
{
    /// Slide width/height aspect numerator & denominator (default `1600` × `900`).
    #[serde(default = "default_slide_w")]
    pub width_units: u32,
    #[serde(default = "default_slide_h")]
    pub height_units: u32,
    #[serde(default)]
    pub slides: Vec<WorkspaceSlide>,
    #[serde(default)]
    pub media: Vec<WorkspaceDocMedia>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkspaceStructuredDoc
{
    Word(WorkspaceWordDoc),
    Spreadsheet(WorkspaceSpreadsheetDoc),
    Presentation(WorkspacePresentationDoc),
}

fn default_span() -> u16
{
    1
}

fn default_slide_w() -> u32
{
    1600
}

fn default_slide_h() -> u32
{
    900
}
