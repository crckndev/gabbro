//! The pictures Discord's client shows files by: a sheet of paper in the
//! colour and with the mark of its kind, told by the file's name.

use std::{cell::RefCell, collections::HashMap};

use iced::advanced::image::Handle;

/// A kind of file, by its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Image,
    Video,
    Acrobat,
    AfterEffects,
    Sketch,
    Illustrator,
    Archive,
    Code,
    Document,
    Spreadsheet,
    Web,
    Audio,
}

impl Kind {
    /// What `name` ends in tells, as Discord's client reads it; a document
    /// for one it doesn't know.
    pub fn of(name: &str) -> Self {
        let name = name.to_lowercase();
        let end = name.rsplit_once('.').map_or("", |(_, end)| end);
        match end {
            "svg" => Self::Web,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tiff" | "avif" | "heic" | "psd" => {
                Self::Image
            }
            "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" | "wmv" => Self::Video,
            "pdf" => Self::Acrobat,
            "sketch" => Self::Sketch,
            "ai" => Self::Illustrator,
            "rar" | "zip" | "7z" | "tar" | "gz" => Self::Archive,
            "c++" | "cpp" | "cc" | "c" | "h" | "hpp" | "mm" | "m" | "json" | "js" | "ts" | "rb"
            | "rake" | "py" | "asm" | "fs" | "pyc" | "dtd" | "cgi" | "bat" | "rss" | "java"
            | "graphml" | "idb" | "lua" | "o" | "gml" | "prl" | "sls" | "conf" | "cmake"
            | "make" | "sln" | "vbe" | "cxx" | "wbf" | "vbs" | "r" | "wml" | "php" | "bash"
            | "applescript" | "fcgi" | "yaml" | "ex" | "exs" | "sh" | "ml" | "actionscript" => {
                Self::Code
            }
            "xls" | "xlsx" | "numbers" | "csv" => Self::Spreadsheet,
            "html" | "xhtml" | "htm" | "xml" | "xsd" | "css" | "styl" => Self::Web,
            "mp3" | "ogg" | "opus" | "wav" | "aiff" | "flac" => Self::Audio,
            _ if end.starts_with("ae") => Self::AfterEffects,
            _ => Self::Document,
        }
    }

    fn drawing(self) -> &'static str {
        macro_rules! art {
            ($name:literal) => {
                include_str!(concat!("../../../assets/icons/files/", $name, ".svg"))
            };
        }
        match self {
            Self::Image => art!("image"),
            Self::Video => art!("video"),
            Self::Acrobat => art!("acrobat"),
            Self::AfterEffects => art!("ae"),
            Self::Sketch => art!("sketch"),
            Self::Illustrator => art!("ai"),
            Self::Archive => art!("archive"),
            Self::Code => art!("code"),
            Self::Document => art!("document"),
            Self::Spreadsheet => art!("spreadsheet"),
            Self::Web => art!("webcode"),
            Self::Audio => art!("audio"),
        }
    }

    /// Its picture, `width` pixels across and a third taller.
    pub fn picture(self, width: u32) -> Handle {
        thread_local! {
            static DRAWN: RefCell<HashMap<(Kind, u32), Handle>> = RefCell::new(HashMap::new());
        }
        if let Some(drawn) = DRAWN.with_borrow(|drawn| drawn.get(&(self, width)).cloned()) {
            return drawn;
        }
        let made = crate::canvas::handle(crate::canvas::svg_fitted(
            self.drawing(),
            width,
            width * 4 / 3,
        ));
        DRAWN.with_borrow_mut(|drawn| {
            if drawn.len() >= 48 {
                drawn.clear();
            }
            drawn.insert((self, width), made.clone());
        });
        made
    }
}

#[cfg(test)]
mod tests {
    use super::Kind;

    #[test]
    fn a_files_picture_is_told_by_its_name() {
        for (name, kind) in [
            ("notes.txt", Kind::Document),
            ("Main.RS", Kind::Document),
            ("app.py", Kind::Code),
            ("a.tar.gz", Kind::Archive),
            ("sheet.csv", Kind::Spreadsheet),
            ("page.html", Kind::Web),
            ("song.flac", Kind::Audio),
            ("no-ending", Kind::Document),
        ] {
            assert_eq!(Kind::of(name), kind, "{name}");
        }
    }
}
