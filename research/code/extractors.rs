//! Content Extractors for the Hagrid Context Panel
//!
//! Provides a unified trait interface for extracting text content from
//! different file formats (PDF, HTML, plain text) with automatic
//! file type detection and routing.
//!
//! ## Architecture
//!
//! ```
//! ContentExtractor trait  ←  PdfExtractor, HtmlExtractor, TextExtractor
//!         │
//!         └── FileTypeRouter::detect_and_extract(path)
//!                 ├── detect_content_type(path)
//!                 └── route to appropriate extractor
//! ```
//!
//! ## Usage
//!
//! ```rust,ignore
//! use extractors::{FileTypeRouter, ContentExtractor};
//!
//! let router = FileTypeRouter::default();
//! let result = router.extract_from_path("document.pdf")?;
//! println!("{} tokens estimated", result.token_estimate);
//! ```

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;

// ============================================================
// Types
// ============================================================

/// Supported content types for extraction.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ContentType {
    Pdf,
    Html,
    Text,
    Structured,
    Unsupported,
}

impl std::fmt::Display for ContentType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContentType::Pdf => write!(f, "pdf"),
            ContentType::Html => write!(f, "html"),
            ContentType::Text => write!(f, "text"),
            ContentType::Structured => write!(f, "structured"),
            ContentType::Unsupported => write!(f, "unsupported"),
        }
    }
}

/// Result of content extraction.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ExtractResult {
    /// Extracted text content.
    pub content: String,
    /// Detected content type.
    pub content_type: ContentType,
    /// Original file name.
    pub file_name: String,
    /// Raw file size in bytes.
    pub byte_count: usize,
    /// Extracted character count.
    pub char_count: usize,
    /// Estimated token count (~4 chars per token).
    pub token_estimate: usize,
    /// File-level metadata (author, title, etc. if available).
    pub metadata: HashMap<String, String>,
}

/// Errors that can occur during content extraction.
#[derive(Debug, thiserror::Error)]
pub enum ExtractionError {
    #[error("Unsupported file format: {0}")]
    UnsupportedFormat(String),

    #[error("I/O error: {0}")]
    IoError(#[from] std::io::Error),

    #[error("Parse error: {0}")]
    ParseError(String),

    #[error("Encryption error: {0}")]
    EncryptionError(String),

    #[error("PDF extraction error: {0}")]
    PdfError(String),

    #[error("HTML extraction error: {0}")]
    HtmlError(String),

    #[error("File too large: {0} bytes exceeds maximum of {1} bytes")]
    FileTooLarge(usize, usize),
}

// ============================================================
// ContentExtractor Trait
// ============================================================

/// Unified trait for extracting text content from files.
///
/// Implementors provide format-specific logic while consumers
/// get a consistent `ExtractResult` regardless of the underlying format.
pub trait ContentExtractor {
    /// Extract text content from raw file bytes.
    fn extract_bytes(&self, bytes: &[u8]) -> Result<String, ExtractionError>;

    /// Extract text content from a file path.
    fn extract_path(&self, path: &Path) -> Result<String, ExtractionError> {
        let bytes = fs::read(path)?;
        self.extract_bytes(&bytes)
    }

    /// Full extraction with metadata. Override in specific extractors
    /// to provide format-specific metadata.
    fn extract_with_metadata(&self, path: &Path) -> Result<ExtractResult, ExtractionError> {
        let bytes = fs::read(path)?;
        let content = self.extract_bytes(&bytes)?;
        Ok(Self::build_result(
            content,
            path,
            bytes.len(),
            HashMap::new(),
        ))
    }

    /// Build a standard ExtractResult from extracted content.
    fn build_result(
        content: String,
        path: &Path,
        byte_count: usize,
        metadata: HashMap<String, String>,
    ) -> ExtractResult {
        let char_count = content.chars().count();
        let token_estimate = char_count.saturating_div(4).max(1);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();

        ExtractResult {
            content,
            content_type: Self::content_type(),
            file_name,
            byte_count,
            char_count,
            token_estimate,
            metadata,
        }
    }

    /// Return the ContentType this extractor handles.
    fn content_type() -> ContentType;
}

// ============================================================
// PdfExtractor
// ============================================================

/// Extracts text from PDF files using `pdf-extract`.
///
/// Wraps `pdf_extract::extract_text_from_mem` with error handling.
/// Falls back to `extract_text_from_mem` (no password) by default.
pub struct PdfExtractor {
    /// Optional password for encrypted PDFs.
    pub password: Option<String>,
    /// Maximum file size in bytes (default: 100 MB).
    pub max_file_size: usize,
}

impl Default for PdfExtractor {
    fn default() -> Self {
        Self {
            password: None,
            max_file_size: 100 * 1024 * 1024, // 100 MB
        }
    }
}

impl PdfExtractor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_password(password: impl Into<String>) -> Self {
        Self {
            password: Some(password.into()),
            max_file_size: 100 * 1024 * 1024,
        }
    }

    /// Extract text per-page, returning a vec of page texts.
    pub fn extract_pages(&self, bytes: &[u8]) -> Result<Vec<String>, ExtractionError> {
        if bytes.len() > self.max_file_size {
            return Err(ExtractionError::FileTooLarge(bytes.len(), self.max_file_size));
        }

        match &self.password {
            Some(password) => pdf_extract::extract_text_from_mem_by_pages(bytes)
                .map_err(|e| ExtractionError::PdfError(e.to_string())),
            None => {
                // If encrypted, try empty password first
                let result = pdf_extract::extract_text_from_mem_by_pages(bytes);
                match result {
                    Ok(pages) => Ok(pages),
                    Err(e) => {
                        // Provide a helpful error for encrypted PDFs without password
                        let msg = e.to_string();
                        if msg.contains("encrypt") || msg.contains("password") {
                            Err(ExtractionError::EncryptionError(
                                "PDF is encrypted. Provide a password using PdfExtractor::with_password()"
                                    .to_string(),
                            ))
                        } else {
                            Err(ExtractionError::PdfError(msg))
                        }
                    }
                }
            }
        }
    }
}

impl ContentExtractor for PdfExtractor {
    fn extract_bytes(&self, bytes: &[u8]) -> Result<String, ExtractionError> {
        if bytes.len() > self.max_file_size {
            return Err(ExtractionError::FileTooLarge(bytes.len(), self.max_file_size));
        }

        match &self.password {
            Some(password) => {
                let text = pdf_extract::extract_text_from_mem_encrypted(bytes, password)
                    .map_err(|e| ExtractionError::PdfError(e.to_string()))?;
                Ok(text)
            }
            None => {
                let text = pdf_extract::extract_text_from_mem(bytes)
                    .map_err(|e| {
                        let msg = e.to_string();
                        if msg.contains("encrypt") || msg.contains("password") {
                            ExtractionError::EncryptionError(
                                "PDF is encrypted. Provide a password via PdfExtractor::with_password()"
                                    .to_string(),
                            )
                        } else {
                            ExtractionError::PdfError(msg)
                        }
                    })?;
                Ok(text)
            }
        }
    }

    fn extract_with_metadata(&self, path: &Path) -> Result<ExtractResult, ExtractionError> {
        let bytes = fs::read(path)?;
        let content = self.extract_bytes(&bytes)?;
        let metadata = self.extract_metadata(&bytes)?;

        Ok(Self::build_result(content, path, bytes.len(), metadata))
    }

    fn content_type() -> ContentType {
        ContentType::Pdf
    }
}

impl PdfExtractor {
    /// Extract PDF metadata (title, author, subject, etc.).
    fn extract_metadata(&self, _bytes: &[u8]) -> Result<HashMap<String, String>, ExtractionError> {
        // pdf-extract currently doesn't expose metadata extraction directly.
        // For production, consider using lopdf directly:
        //
        // ```rust,ignore
        // let doc = lopdf::Document::load_mem(bytes)?;
        // if let Ok(info) = doc.trailer.get(b"Info") {
        //     // Extract metadata dictionary...
        // }
        // ```
        //
        // For now, return an empty map.
        Ok(HashMap::new())
    }
}

// ============================================================
// HtmlExtractor (using scraper)
// ============================================================

/// Extracts text from HTML files using `scraper` (CSS selectors).
///
/// Provides full control over which elements to extract and how to
/// format the output. For simpler HTML-to-text conversion, see
/// `Html2TextExtractor`.
pub struct HtmlExtractor {
    /// CSS selector for the main content area.
    /// If set, only elements matching this selector and their children
    /// are extracted.  If None, the entire document is extracted.
    pub content_selector: Option<String>,

    /// Whether to include link URLs in the output as `[text](url)`.
    pub preserve_links: bool,

    /// Whether to include image alt text.
    pub include_alt_text: bool,

    /// Whether to strip script, style, nav, footer, header elements.
    pub strip_non_content: bool,

    /// Maximum input size in bytes (default: 10 MB).
    pub max_input_size: usize,
}

impl Default for HtmlExtractor {
    fn default() -> Self {
        Self {
            content_selector: None,
            preserve_links: true,
            include_alt_text: true,
            strip_non_content: true,
            max_input_size: 10 * 1024 * 1024, // 10 MB
        }
    }
}

impl HtmlExtractor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the CSS selector for the content area.
    pub fn with_content_selector(mut self, selector: impl Into<String>) -> Self {
        self.content_selector = Some(selector.into());
        self
    }

    /// Set whether to preserve links.
    pub fn with_links(mut self, preserve: bool) -> Self {
        self.preserve_links = preserve;
        self
    }

    // ----- Internal extraction helpers -----

    /// Collect text from an element tree, handling block-level spacing.
    fn collect_text<'a>(
        el: &scraper::ElementRef<'a>,
        parts: &mut Vec<String>,
        preserve_links: bool,
        include_alt: bool,
        strip_non_content: bool,
    ) {
        let tag = el.value().name();

        // Skip non-content elements
        if strip_non_content {
            if matches!(
                tag,
                "script" | "style" | "noscript" | "svg" | "canvas"
            ) {
                return;
            }
        }

        // Handle <img> alt text
        if tag == "img" && include_alt {
            if let Some(alt) = el.attr("alt") {
                let trimmed = alt.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                    return;
                }
            }
        }

        // Handle <a> links with URL preservation
        if tag == "a" && preserve_links {
            let text: String = el.text().collect();
            let trimmed = text.trim().to_string();
            if let Some(href) = el.attr("href") {
                if !trimmed.is_empty() && !href.is_empty() {
                    parts.push(format!("[{}]({})", trimmed, href));
                    // Don't also add the text as plain text — return early
                    return;
                }
            }
        }

        // Add block-level spacing before block elements
        let is_block = matches!(
            tag,
            "p" | "div"
                | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                | "li" | "blockquote" | "section" | "article"
                | "header" | "footer" | "tr" | "br" | "hr"
                | "table" | "thead" | "tbody" | "tfoot"
                | "ul" | "ol" | "dl" | "dd" | "dt"
                | "pre" | "figure" | "figcaption"
                | "details" | "summary"
        );

        if is_block {
            // Add blank line between blocks (but not double blanks)
            if let Some(last) = parts.last() {
                if !last.is_empty() {
                    parts.push(String::new());
                }
            }
        }

        // Handle <li> with bullet prefix
        if tag == "li" {
            parts.push("• ".to_string());
        }

        // Handle <th>/<td> with tab separation for tables
        if tag == "td" || tag == "th" {
            // We don't add separator here; table cells are inline-extracted
        }

        // Recursively process child nodes
        for child in el.children() {
            if let Some(child_el) = scraper::ElementRef::wrap(child) {
                Self::collect_text(
                    &child_el,
                    parts,
                    preserve_links,
                    include_alt,
                    strip_non_content,
                );
            } else {
                // Text node
                if let scraper::Node::Text(text) = child.value() {
                    let trimmed = trim_text(text);
                    if !trimmed.is_empty() {
                        parts.push(trimmed.to_string());
                    }
                }
            }
        }

        // Add block-level spacing after certain elements
        if matches!(tag, "li" | "tr" | "br" | "hr" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "figure") {
            parts.push(String::new());
        }
    }
}

impl ContentExtractor for HtmlExtractor {
    fn extract_bytes(&self, bytes: &[u8]) -> Result<String, ExtractionError> {
        if bytes.len() > self.max_input_size {
            return Err(ExtractionError::FileTooLarge(bytes.len(), self.max_input_size));
        }

        let html_str = std::str::from_utf8(bytes)
            .map_err(|e| ExtractionError::ParseError(format!("Invalid UTF-8: {}", e)))?;

        let document = scraper::Html::parse_document(html_str);
        let mut parts = Vec::new();

        if let Some(selector_str) = &self.content_selector {
            // Only extract from elements matching the content selector
            let selector = scraper::Selector::parse(selector_str)
                .map_err(|e| ExtractionError::HtmlError(format!("Invalid selector: {}", e)))?;

            for element in document.select(&selector) {
                Self::collect_text(
                    &element,
                    &mut parts,
                    self.preserve_links,
                    self.include_alt_text,
                    self.strip_non_content,
                );
            }
        } else {
            // Extract from the entire body, or root if no body
            let body_sel = scraper::Selector::parse("body").unwrap();
            if let Some(body) = document.select(&body_sel).next() {
                Self::collect_text(
                    &body,
                    &mut parts,
                    self.preserve_links,
                    self.include_alt_text,
                    self.strip_non_content,
                );
            } else {
                let root = document.root_element();
                Self::collect_text(
                    &root,
                    &mut parts,
                    self.preserve_links,
                    self.include_alt_text,
                    self.strip_non_content,
                );
            }
        }

        // Join with newlines and collapse multiple blank lines
        let text = collapse_blank_lines(parts.join("\n"));
        Ok(text)
    }

    fn content_type() -> ContentType {
        ContentType::Html
    }
}

// ============================================================
// Html2TextExtractor (using html2text)
// ============================================================

/// Extracts clean plain text from HTML using `html2text`.
///
/// Simpler than `HtmlExtractor` — no CSS selectors, but handles
/// lists, tables, blockquotes, and word wrapping automatically.
/// Best for LLM context ingestion where clean readable text is needed.
pub struct Html2TextExtractor {
    /// Line width for word wrapping (default: 100).
    pub line_width: usize,
}

impl Default for Html2TextExtractor {
    fn default() -> Self {
        Self { line_width: 100 }
    }
}

impl Html2TextExtractor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_line_width(width: usize) -> Self {
        Self { line_width: width }
    }
}

impl ContentExtractor for Html2TextExtractor {
    fn extract_bytes(&self, bytes: &[u8]) -> Result<String, ExtractionError> {
        // html2text::from_read accepts any io::Read
        let text = html2text::from_read(bytes, self.line_width)
            .map_err(|e| ExtractionError::HtmlError(e.to_string()))?;
        Ok(text)
    }

    fn content_type() -> ContentType {
        ContentType::Html
    }
}

// ============================================================
// TextExtractor
// ============================================================

/// Extracts plain text from .txt, .md, .rst, and similar text files.
///
/// Reads the file as UTF-8 text. Optionally handles common text
/// file variations like BOM markers and line ending normalization.
pub struct TextExtractor {
    /// Maximum file size in bytes (default: 10 MB).
    pub max_file_size: usize,
    /// Whether to normalize line endings (CRLF → LF, CR → LF).
    pub normalize_line_endings: bool,
    /// Whether to strip BOM markers.
    pub strip_bom: bool,
}

impl Default for TextExtractor {
    fn default() -> Self {
        Self {
            max_file_size: 10 * 1024 * 1024,
            normalize_line_endings: true,
            strip_bom: true,
        }
    }
}

impl TextExtractor {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ContentExtractor for TextExtractor {
    fn extract_bytes(&self, bytes: &[u8]) -> Result<String, ExtractionError> {
        if bytes.len() > self.max_file_size {
            return Err(ExtractionError::FileTooLarge(bytes.len(), self.max_file_size));
        }

        let mut text = String::from_utf8(bytes.to_vec())
            .map_err(|e| ExtractionError::ParseError(format!("Invalid UTF-8: {}", e)))?;

        // Strip UTF-8 BOM
        if self.strip_bom && text.starts_with('\u{FEFF}') {
            text = text[1..].to_string();
        }

        // Normalize line endings
        if self.normalize_line_endings {
            text = text.replace("\r\n", "\n").replace('\r', "\n");
        }

        Ok(text)
    }

    fn content_type() -> ContentType {
        ContentType::Text
    }
}

// ============================================================
// File Type Router
// ============================================================

/// Detects file type and routes to the appropriate extractor.
///
/// Uses a two-pass detection strategy:
/// 1. Magic bytes via the `infer` crate (for binary formats like PDF)
/// 2. File extension fallback (for text formats like HTML, TXT)
pub struct FileTypeRouter {
    /// PDF extractor instance.
    pub pdf_extractor: PdfExtractor,
    /// HTML extractor (scraper-based with CSS selectors).
    pub html_extractor: HtmlExtractor,
    /// HTML extractor (html2text-based for clean plain text).
    pub html2text_extractor: Html2TextExtractor,
    /// Plain text extractor.
    pub text_extractor: TextExtractor,
    /// Maximum file size in bytes across all extractors.
    pub max_file_size: usize,
}

impl Default for FileTypeRouter {
    fn default() -> Self {
        Self {
            pdf_extractor: PdfExtractor::default(),
            html_extractor: HtmlExtractor::default(),
            html2text_extractor: Html2TextExtractor::default(),
            text_extractor: TextExtractor::default(),
            max_file_size: 100 * 1024 * 1024, // 100 MB
        }
    }
}

impl FileTypeRouter {
    pub fn new() -> Self {
        Self::default()
    }

    // ----- Detection -----

    /// Detect the content type from a file path.
    ///
    /// Strategy:
    /// 1. Read first 8KB for magic byte detection (handles PDF, binary formats)
    /// 2. Fall back to file extension for text-based formats
    pub fn detect_content_type(&self, path: &Path) -> ContentType {
        // Try magic bytes first
        if let Ok(Some(kind)) = detect_from_magic(path) {
            match kind.mime_type() {
                "application/pdf" => return ContentType::Pdf,
                mime if mime.starts_with("text/html") => return ContentType::Html,
                mime if mime.starts_with("text/") => return ContentType::Text,
                _ => {} // Fall through to extension-based check
            }
        }

        // Fall back to extension
        detect_from_extension(path).unwrap_or(ContentType::Unsupported)
    }

    /// Detect content type from raw bytes (for in-memory detection).
    pub fn detect_content_type_from_bytes(&self, bytes: &[u8], extension_hint: Option<&str>) -> ContentType {
        // Try magic bytes
        if let Some(kind) = infer::get(bytes) {
            match kind.mime_type() {
                "application/pdf" => return ContentType::Pdf,
                mime if mime.starts_with("text/html") => return ContentType::Html,
                mime if mime.starts_with("text/") => return ContentType::Text,
                _ => {}
            }
        }

        // Fall back to extension hint
        if let Some(ext) = extension_hint {
            let ext = ext.to_lowercase();
            match ext.as_str() {
                "pdf" => ContentType::Pdf,
                "html" | "htm" | "xhtml" => ContentType::Html,
                "txt" | "text" | "md" | "markdown" | "rst" => ContentType::Text,
                "json" | "xml" | "yaml" | "yml" | "toml" | "csv" => ContentType::Structured,
                _ => ContentType::Unsupported,
            }
        } else {
            ContentType::Unsupported
        }
    }

    // ----- Routing -----

    /// Extract content from a file path, detecting the type automatically.
    pub fn extract_from_path(&self, path: &Path) -> Result<ExtractResult, ExtractionError> {
        let content_type = self.detect_content_type(path);

        match content_type {
            ContentType::Pdf => self.pdf_extractor.extract_with_metadata(path),
            ContentType::Html => self.html_extractor.extract_with_metadata(path),
            ContentType::Text => self.text_extractor.extract_with_metadata(path),
            ContentType::Structured => self.text_extractor.extract_with_metadata(path),
            ContentType::Unsupported => {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("unknown");
                Err(ExtractionError::UnsupportedFormat(format!(
                    "No extractor available for '.{}' files",
                    ext
                )))
            }
        }
    }

    /// Extract content from raw bytes with a filename/extension hint.
    pub fn extract_from_bytes(
        &self,
        bytes: &[u8],
        filename: &str,
    ) -> Result<ExtractResult, ExtractionError> {
        if bytes.len() > self.max_file_size {
            return Err(ExtractionError::FileTooLarge(bytes.len(), self.max_file_size));
        }

        let ext = Path::new(filename).extension().and_then(|e| e.to_str());
        let content_type = self.detect_content_type_from_bytes(bytes, ext);
        let path = Path::new(filename);

        match content_type {
            ContentType::Pdf => {
                let content = self.pdf_extractor.extract_bytes(bytes)?;
                Ok(PdfExtractor::build_result(content, path, bytes.len(), HashMap::new()))
            }
            ContentType::Html => {
                let content = self.html_extractor.extract_bytes(bytes)?;
                Ok(HtmlExtractor::build_result(content, path, bytes.len(), HashMap::new()))
            }
            ContentType::Text | ContentType::Structured => {
                let content = self.text_extractor.extract_bytes(bytes)?;
                Ok(TextExtractor::build_result(content, path, bytes.len(), HashMap::new()))
            }
            ContentType::Unsupported => {
                Err(ExtractionError::UnsupportedFormat(format!(
                    "No extractor available for '{}'",
                    filename
                )))
            }
        }
    }

    /// Extract content as clean plain text using html2text (for HTML files).
    /// Falls back to html2text for HTML, standard extractors for others.
    pub fn extract_as_plain_text(&self, path: &Path) -> Result<ExtractResult, ExtractionError> {
        let content_type = self.detect_content_type(path);

        match content_type {
            ContentType::Html => self.html2text_extractor.extract_with_metadata(path),
            _ => self.extract_from_path(path),
        }
    }

    /// Register a custom password for PDF decryption.
    pub fn with_pdf_password(mut self, password: impl Into<String>) -> Self {
        self.pdf_extractor.password = Some(password.into());
        self
    }

    /// Set a content area CSS selector for HTML extraction.
    pub fn with_content_selector(mut self, selector: impl Into<String>) -> Self {
        self.html_extractor.content_selector = Some(selector.into());
        self
    }
}

// ============================================================
// Helper Functions
// ============================================================

/// Detect file type from magic bytes using the `infer` crate.
fn detect_from_magic(path: &Path) -> Result<Option<infer::Type>, ExtractionError> {
    let mut file = fs::File::open(path)?;
    let mut buf = [0u8; 8192];
    let n = file.read(&mut buf).unwrap_or(0);
    if n == 0 {
        return Ok(None);
    }
    Ok(infer::get(&buf[..n]))
}

/// Detect content type from file extension.
fn detect_from_extension(path: &Path) -> Option<ContentType> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    match ext.as_str() {
        "pdf" => Some(ContentType::Pdf),
        "html" | "htm" | "xhtml" => Some(ContentType::Html),
        "txt" | "text" => Some(ContentType::Text),
        "md" | "markdown" | "rst" | "adoc" | "asciidoc" | "rtf" => Some(ContentType::Text),
        "json" | "xml" | "yaml" | "yml" | "toml" | "csv" | "tsv" | "ini" | "cfg" | "conf" => {
            Some(ContentType::Structured)
        }
        _ => None,
    }
}

/// Trim whitespace from text, but preserve internal spacing.
fn trim_text(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() && c != '\u{00A0}')
}

/// Collapse runs of 3+ blank lines into a maximum of 2 blank lines.
fn collapse_blank_lines(text: String) -> String {
    let mut result = String::with_capacity(text.len());
    let mut blank_count = 0;

    for line in text.lines() {
        if line.trim().is_empty() {
            blank_count += 1;
            if blank_count <= 1 {
                result.push_str("\n\n");
            }
        } else {
            blank_count = 0;
            if !result.is_empty() && !result.ends_with('\n') {
                result.push('\n');
            }
            result.push_str(line);
            result.push('\n');
        }
    }

    // Trim trailing whitespace
    let trimmed = result.trim_end().to_string();
    trimmed
}

// ============================================================
// Token Estimation Utilities
// ============================================================

/// Estimate the number of tokens in a text string.
///
/// This uses the common rule of thumb: ~4 characters per token for English text.
/// For mixed content (code, CJK, etc.), adjust the divisor.
///
/// ## Examples
///
/// ```rust,ignore
/// let tokens = estimate_tokens("Hello world, this is a test.");
/// assert_eq!(tokens, 7);  // 28 chars / 4 = 7
/// ```
pub fn estimate_tokens(text: &str) -> usize {
    let char_count = text.chars().count();
    if char_count == 0 {
        return 0;
    }
    char_count.saturating_div(4).max(1)
}

/// Truncate text to fit within a token budget.
///
/// Tries to break at a sentence boundary for cleaner output.
pub fn truncate_to_token_budget(text: &str, max_tokens: usize) -> String {
    let max_chars = max_tokens.saturating_mul(4);
    if text.chars().count() <= max_chars {
        return text.to_string();
    }

    // Try to break at a sentence boundary within the budget
    let mut end = max_chars;
    let chars: Vec<char> = text.chars().collect();

    // Look backwards for a sentence-ending punctuation followed by space or end
    let search_start = end.saturating_sub(200); // look back up to 200 chars
    for i in (search_start..end).rev() {
        if matches!(chars[i], '.' | '!' | '?' | '\n') {
            if i + 1 >= chars.len() || chars[i + 1] == ' ' || chars[i + 1] == '\n' {
                end = i + 1;
                break;
            }
        }
    }

    let truncated: String = chars[..end].iter().collect();
    format!("{}...\n\n[Content truncated to ~{} tokens]", truncated, max_tokens)
}

// ============================================================
// Tests
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_text_extractor_utf8() {
        let extractor = TextExtractor::new();
        let bytes = b"Hello, world!";
        let result = extractor.extract_bytes(bytes).unwrap();
        assert_eq!(result, "Hello, world!");
    }

    #[test]
    fn test_text_extractor_bom() {
        let extractor = TextExtractor::new();
        let mut bytes = vec![0xEF, 0xBB, 0xBF]; // UTF-8 BOM
        bytes.extend_from_slice(b"Hello, world!");
        let result = extractor.extract_bytes(&bytes).unwrap();
        assert_eq!(result, "Hello, world!");
    }

    #[test]
    fn test_text_extractor_line_endings() {
        let extractor = TextExtractor::new();
        let bytes = b"Line1\r\nLine2\rLine3\nLine4";
        let result = extractor.extract_bytes(bytes).unwrap();
        assert_eq!(result, "Line1\nLine2\nLine3\nLine4");
    }

    #[test]
    fn test_pdf_extractor_too_large() {
        let extractor = PdfExtractor {
            max_file_size: 10, // 10 bytes!
            ..Default::default()
        };
        let result = extractor.extract_bytes(&[0u8; 100]);
        assert!(matches!(result, Err(ExtractionError::FileTooLarge(..))));
    }

    #[test]
    fn test_detect_from_extension() {
        assert_eq!(
            detect_from_extension(Path::new("doc.pdf")),
            Some(ContentType::Pdf)
        );
        assert_eq!(
            detect_from_extension(Path::new("page.html")),
            Some(ContentType::Html)
        );
        assert_eq!(
            detect_from_extension(Path::new("readme.txt")),
            Some(ContentType::Text)
        );
        assert_eq!(
            detect_from_extension(Path::new("notes.md")),
            Some(ContentType::Text)
        );
        assert_eq!(
            detect_from_extension(Path::new("data.json")),
            Some(ContentType::Structured)
        );
        assert_eq!(detect_from_extension(Path::new("image.png")), None);
        assert_eq!(detect_from_extension(Path::new("noext")), None);
    }

    #[test]
    fn test_estimate_tokens() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("a"), 1);
        assert_eq!(estimate_tokens("Hello world!"), 3); // 12 chars / 4 = 3
        assert_eq!(
            estimate_tokens("The quick brown fox jumps over the lazy dog."),
            11
        ); // 43 chars / 4 = 10.75 → 10, max(1) → 10
    }

    #[test]
    fn test_truncate_to_token_budget_small() {
        let text = "Hello, world!";
        let result = truncate_to_token_budget(text, 1000);
        assert_eq!(result, text);
    }

    #[test]
    fn test_truncate_to_token_budget_truncated() {
        let text = "This is a long sentence that should be truncated. And another one. And a third.";
        let result = truncate_to_token_budget(text, 5); // ~20 chars
        assert!(result.contains("[Content truncated to ~5 tokens]"));
        assert!(result.len() < text.len());
    }

    #[test]
    fn test_html_extractor_basic() {
        let extractor = HtmlExtractor::new();
        let html = b"<html><body><h1>Title</h1><p>Hello, world!</p></body></html>";
        let result = extractor.extract_bytes(html).unwrap();
        assert!(result.contains("Title"));
        assert!(result.contains("Hello, world!"));
    }

    #[test]
    fn test_html_extractor_strips_scripts() {
        let extractor = HtmlExtractor::new();
        let html = b"<html><body><script>alert('xss');</script><p>Content</p></body></html>";
        let result = extractor.extract_bytes(html).unwrap();
        assert!(!result.contains("alert"));
        assert!(result.contains("Content"));
    }

    #[test]
    fn test_html_extractor_with_selector() {
        let extractor = HtmlExtractor::new().with_content_selector("main");
        let html = b"<html><body>
            <nav>Nav stuff</nav>
            <main><p>Main content</p></main>
            <footer>Footer stuff</footer>
        </body></html>";
        let result = extractor.extract_bytes(html).unwrap();
        assert!(result.contains("Main content"));
        assert!(!result.contains("Nav stuff"));
        assert!(!result.contains("Footer stuff"));
    }

    #[test]
    fn test_html_extractor_link_preservation() {
        let extractor = HtmlExtractor::new();
        let html = b"<html><body><p>Visit <a href='https://example.com'>Example</a>.</p></body></html>";
        let result = extractor.extract_bytes(html).unwrap();
        assert!(result.contains("[Example](https://example.com)"));
    }

    #[test]
    fn test_router_detection() {
        let router = FileTypeRouter::new();
        assert_eq!(
            router.detect_content_type(Path::new("doc.pdf")),
            ContentType::Pdf
        );
        assert_eq!(
            router.detect_content_type(Path::new("page.html")),
            ContentType::Html
        );
        assert_eq!(
            router.detect_content_type(Path::new("readme.txt")),
            ContentType::Text
        );
    }

    #[test]
    fn test_router_extract_text() {
        let router = FileTypeRouter::new();
        // Create a temp file and test extraction
        let tmp_dir = std::env::temp_dir();
        let tmp_path = tmp_dir.join("hagrid_test.txt");
        std::fs::write(&tmp_path, b"Hello from Hagrid!").unwrap();

        let result = router.extract_from_path(&tmp_path).unwrap();
        assert_eq!(result.content.trim(), "Hello from Hagrid!");
        assert_eq!(result.content_type, ContentType::Text);
        assert_eq!(result.file_name, "hagrid_test.txt");

        std::fs::remove_file(&tmp_path).ok();
    }

    #[test]
    fn test_collapse_blank_lines() {
        let input = "Line1\n\n\n\nLine2\n\n\nLine3".to_string();
        let result = collapse_blank_lines(input);
        assert_eq!(result, "Line1\n\nLine2\n\nLine3");
    }

    #[test]
    fn test_html2text_extractor_basic() {
        let extractor = Html2TextExtractor::new();
        let html = b"<h1>Title</h1><ul><li>Item A</li><li>Item B</li></ul>";
        let result = extractor.extract_bytes(html).unwrap();
        // html2text formats lists with * bullets
        assert!(result.contains("Title"));
        assert!(result.contains("Item A"));
        assert!(result.contains("Item B"));
    }
}
