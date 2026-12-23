//! Line breaks: kept as they are in the file and converted only on request.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
    Cr,
}

/// What a document uses, for the status bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEndings {
    Uniform(LineEnding),
    Mixed,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }

    /// What a new file uses: CRLF on Windows, LF everywhere else.
    pub fn platform_default() -> Self {
        if cfg!(windows) { Self::CrLf } else { Self::Lf }
    }

    /// Rewrites every line break in `text` as this one.
    pub(crate) fn normalize(self, text: &str) -> String {
        let mut normalized = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find(['\r', '\n']) {
            normalized.push_str(&rest[..at]);
            normalized.push_str(self.as_str());
            let break_len = if rest[at..].starts_with("\r\n") { 2 } else { 1 };
            rest = &rest[at + break_len..];
        }
        normalized.push_str(rest);
        normalized
    }
}

/// Running totals, so the status bar never has to scan the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LineEndingCounts {
    lf: usize,
    crlf: usize,
    cr: usize,
}

impl LineEndingCounts {
    pub(crate) fn of<'a>(chunks: impl Iterator<Item = &'a str>) -> Self {
        let mut counts = Self::default();
        let mut after_cr = false;
        for byte in chunks.flat_map(str::bytes) {
            match byte {
                b'\n' if after_cr => {
                    counts.cr -= 1;
                    counts.crlf += 1;
                }
                b'\n' => counts.lf += 1,
                b'\r' => counts.cr += 1,
                _ => {}
            }
            after_cr = byte == b'\r';
        }
        counts
    }

    pub(crate) fn swap(&mut self, before: Self, after: Self) {
        // Added first: a partial count can see half of a CRLF as a lone LF that the total lacks.
        self.lf = self.lf + after.lf - before.lf;
        self.crlf = self.crlf + after.crlf - before.crlf;
        self.cr = self.cr + after.cr - before.cr;
    }

    /// `None` when the text has no line break.
    pub(crate) fn summary(self) -> Option<LineEndings> {
        match (self.lf > 0, self.crlf > 0, self.cr > 0) {
            (false, false, false) => None,
            (true, false, false) => Some(LineEndings::Uniform(LineEnding::Lf)),
            (false, true, false) => Some(LineEndings::Uniform(LineEnding::CrLf)),
            (false, false, true) => Some(LineEndings::Uniform(LineEnding::Cr)),
            _ => Some(LineEndings::Mixed),
        }
    }

    pub(crate) fn most_common(self) -> LineEnding {
        if self.crlf >= self.lf && self.crlf >= self.cr {
            LineEnding::CrLf
        } else if self.lf >= self.cr {
            LineEnding::Lf
        } else {
            LineEnding::Cr
        }
    }
}
