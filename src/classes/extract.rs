// Local PDF text extraction for syllabus files. Pure Rust through pdf-extract,
// so no Python or external tools are needed.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

pub const EMPTY_PDF_MESSAGE: &str =
    "This PDF has no readable text. Scanned or image-only PDFs are not supported.";
pub const BAD_PDF_MESSAGE: &str =
    "Could not read that PDF. Make sure it is a valid, text-based PDF.";

/// Extracts cleaned text from a PDF syllabus. Fails with a clear message for
/// scanned / image-only PDFs and for malformed files.
pub fn extract_pdf_text(path: &Path) -> Result<String, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "pdf" {
        return Err("Please choose a PDF syllabus file.".to_string());
    }
    let bytes = std::fs::read(path)
        .map_err(|_| "Could not open that file. Check that it still exists and is not in use.".to_string())?;
    if bytes.is_empty() {
        return Err(EMPTY_PDF_MESSAGE.to_string());
    }
    let extracted = catch_unwind(AssertUnwindSafe(|| pdf_extract::extract_text_from_mem(&bytes)))
        .map_err(|_| BAD_PDF_MESSAGE.to_string())?;
    let text = extracted.map_err(|_| BAD_PDF_MESSAGE.to_string())?;
    let cleaned = clean_syllabus_text(&text);
    let letters = cleaned.chars().filter(|c| c.is_alphanumeric()).count();
    if letters < 20 {
        return Err(EMPTY_PDF_MESSAGE.to_string());
    }
    Ok(cleaned)
}

/// Stable FNV-1a 64-bit fingerprint of cleaned syllabus text. Used to detect a
/// re-import of the same PDF even if the model words the title differently.
pub fn text_fingerprint(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:016x}", hash)
}

/// Normalizes line endings, drops control characters and collapses runs of
/// whitespace so the model sees compact, readable syllabus text.
pub fn clean_syllabus_text(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(normalized.len());
    let mut last_blank = false;
    for line in normalized.split('\n') {
        let cleaned: String = line
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
            .map(|c| if c == '\t' { ' ' } else { c })
            .collect();
        let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            if !last_blank && !out.is_empty() {
                out.push('\n');
                last_blank = true;
            }
        } else {
            out.push_str(&collapsed);
            out.push('\n');
            last_blank = false;
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_whitespace_and_control_chars() {
        let raw = "  ME 310   Mechanics of Solids \r\n\r\n\r\nInstructor:\tDr. Smith\u{0007}\r\nOffice hours: Tue 2-4  \r\n";
        let out = clean_syllabus_text(raw);
        assert_eq!(out, "ME 310 Mechanics of Solids\n\nInstructor: Dr. Smith\nOffice hours: Tue 2-4");
    }

    #[test]
    fn rejects_missing_and_non_pdf_files() {
        let missing = std::env::temp_dir().join("miffy_classes_missing_file.pdf");
        let err = extract_pdf_text(&missing).unwrap_err();
        assert!(err.contains("Could not open"));
        let txt = std::env::temp_dir().join("miffy_classes_not_a_pdf.txt");
        let _ = std::fs::write(&txt, b"hello");
        let err = extract_pdf_text(&txt).unwrap_err();
        assert!(err.contains("PDF"));
        let _ = std::fs::remove_file(&txt);
    }

    fn sample_text_pdf(text: &str) -> Vec<u8> {
        let escaped = text.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        let content = format!("BT /F1 12 Tf 72 720 Td ({}) Tj ET", escaped);
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), content),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, obj) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, obj).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for off in offsets {
            pdf.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                objects.len() + 1,
                xref
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn extracts_text_from_a_valid_pdf_and_fingerprints_it() {
        let path = std::env::temp_dir().join(format!("miffy_classes_valid_{}.pdf", std::process::id()));
        let pdf = sample_text_pdf("ME 310 Mechanics of Solids. Midterm exam on February 19. Final exam on May 10.");
        std::fs::write(&path, &pdf).unwrap();
        let text = extract_pdf_text(&path).unwrap();
        assert!(text.contains("Mechanics of Solids"), "extracted: {:?}", text);
        assert!(text.contains("Midterm exam on February 19"), "extracted: {:?}", text);
        let _ = std::fs::remove_file(&path);
        assert_eq!(text_fingerprint("abc"), text_fingerprint("abc"));
        assert_ne!(text_fingerprint("abc"), text_fingerprint("abd"));
        assert_eq!(text_fingerprint("abc").len(), 16);
    }

    #[test]
    fn rejects_empty_and_corrupt_pdfs() {
        let empty = std::env::temp_dir().join(format!("miffy_classes_empty_{}.pdf", std::process::id()));
        let _ = std::fs::write(&empty, b"");
        let err = extract_pdf_text(&empty).unwrap_err();
        assert_eq!(err, EMPTY_PDF_MESSAGE);
        let _ = std::fs::write(&empty, b"%PDF-1.4 not really a pdf");
        let err = extract_pdf_text(&empty).unwrap_err();
        assert_eq!(err, BAD_PDF_MESSAGE);
        let _ = std::fs::remove_file(&empty);
    }
}
