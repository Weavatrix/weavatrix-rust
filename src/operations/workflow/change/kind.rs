#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ChangeKind {
    Added,
    Removed,
    Body,
    Signature,
    Export,
    DocOnly,
    LineShift,
    Relocated,
    FileLevel,
    /// The caller named this file. The worktree matches the baseline, so each
    /// declared symbol is a hypothetical seed rather than a measured edit.
    FileScope,
}

impl ChangeKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Body => "body",
            Self::Signature => "signature",
            Self::Export => "export",
            Self::DocOnly => "doc_only",
            Self::LineShift => "line_shift",
            Self::Relocated => "relocated",
            Self::FileLevel => "file_level",
            Self::FileScope => "file_scope",
        }
    }

    pub(super) fn walk(self) -> bool {
        matches!(
            self,
            Self::Added
                | Self::Removed
                | Self::Body
                | Self::Signature
                | Self::Export
                | Self::Relocated
                | Self::FileLevel
                | Self::FileScope
        )
    }
}
