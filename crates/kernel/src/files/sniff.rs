//! A file's type told by its content (ADR 031): magic numbers for the binary types, valid UTF-8 without NUL for
//! text. The client's name and declared type are never read. A text file takes the field's first declared text
//! type: `csv` and `txt` cannot be told apart by content.
use manifest::FileKind;

/// The type of `bytes` among `allowed`, or `None` when the content is none of them (or empty).
pub(crate) fn kind_of(bytes: &[u8], allowed: &[FileKind]) -> Option<FileKind> {
    let binary = if bytes.starts_with(b"%PDF-") {
        Some(FileKind::Pdf)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(FileKind::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(FileKind::Jpeg)
    } else if bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(FileKind::Webp)
    } else {
        None
    };
    match binary {
        Some(k) => allowed.contains(&k).then_some(k),
        None if !bytes.is_empty() && !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() => {
            allowed
                .iter()
                .copied()
                .find(|k| matches!(k, FileKind::Csv | FileKind::Txt))
        }
        None => None,
    }
}

/// Unicode's direction controls: format characters, not control ones, that reorder what follows them on screen
/// (`report\u{202E}fdp.exe` shows as if it ended in `.pdf`).
fn bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

/// The name kept for display: the last path part, without control or direction characters, trimmed and capped;
/// never empty.
pub(crate) fn display_name(name: &str, max_chars: usize) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last
        .chars()
        .filter(|c| !c.is_control() && !bidi_control(*c))
        .collect::<String>()
        .trim()
        .chars()
        .take(max_chars)
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        "file".to_string()
    } else {
        clean
    }
}

/// The type's name as a record's metadata holds it.
pub(crate) fn kind_name(k: FileKind) -> &'static str {
    match k {
        FileKind::Pdf => "pdf",
        FileKind::Png => "png",
        FileKind::Jpeg => "jpeg",
        FileKind::Webp => "webp",
        FileKind::Csv => "csv",
        FileKind::Txt => "txt",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FileKind::*;

    #[test]
    fn the_type_is_the_contents_never_the_name() {
        let pdf = b"%PDF-1.7\n...".as_slice();
        assert_eq!(kind_of(pdf, &[Pdf]), Some(Pdf));
        // A PDF named and sent as a PNG is still a PDF: refused where only PNG is taken.
        assert_eq!(kind_of(pdf, &[Png]), None);
        assert_eq!(kind_of(b"\x89PNG\r\n\x1a\n....", &[Png, Pdf]), Some(Png));
        assert_eq!(kind_of(&[0xFF, 0xD8, 0xFF, 0xE0, 0], &[Jpeg]), Some(Jpeg));
        assert_eq!(kind_of(b"RIFF\x10\0\0\0WEBPVP8 ", &[Webp]), Some(Webp));
        // The whole signature, not its first bytes: a WAV is RIFF too, and one byte off is not a PNG.
        assert_eq!(kind_of(b"RIFF\x10\0\0\0WAVEfmt ", &[Webp]), None);
        assert_eq!(kind_of(b"\x89PNX\r\n\x1a\n....", &[Png]), None);
        // Active content is text: refused unless the field takes text, and then it is plain text, never HTML.
        let html = b"<svg onload=alert(1)>".as_slice();
        assert_eq!(kind_of(html, &[Pdf, Png]), None);
        assert_eq!(kind_of(html, &[Txt]), Some(Txt));
        // Text takes the field's first text type; NUL or invalid UTF-8 is not text; nothing is not a file.
        assert_eq!(kind_of(b"a,b\n1,2\n", &[Pdf, Csv, Txt]), Some(Csv));
        assert_eq!(kind_of(b"a\0b", &[Txt]), None);
        assert_eq!(kind_of(&[0xC3, 0x28], &[Txt]), None);
        assert_eq!(kind_of(b"", &[Txt]), None);
    }

    #[test]
    fn a_display_name_has_no_path_or_control_characters() {
        assert_eq!(display_name("../../etc/passwd", 200), "passwd");
        assert_eq!(display_name("C:\\Users\\x\\report.pdf", 200), "report.pdf");
        assert_eq!(display_name("a\r\nb\u{0}.pdf", 200), "ab.pdf");
        assert_eq!(display_name(" .. ", 200), "file");
        assert_eq!(display_name(".", 200), "file");
        // A direction control cannot make a name end in what it does not end in.
        for (name, shown) in [
            ("report\u{202E}fdp.exe", "reportfdp.exe"),
            ("\u{2066}a\u{200F}.pdf", "a.pdf"),
        ] {
            let wall = "ADR 031: a direction control kept in a display name";
            assert_eq!(display_name(name, 200), shown, "{wall}");
        }
        assert_eq!(display_name("", 200), "file");
        assert_eq!(display_name("abcdef.pdf", 3), "abc");
    }
}
