use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A member's role on a project. Each role includes the rights of the roles
/// below it: viewer < reviewer < editor < owner.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum ProjectRole {
    Viewer,
    Reviewer,
    Editor,
    Owner,
}

impl ProjectRole {
    pub fn can_read(self) -> bool {
        true
    }
    pub fn can_compile(self) -> bool {
        true
    }
    pub fn can_comment(self) -> bool {
        self >= Self::Reviewer
    }
    pub fn can_suggest(self) -> bool {
        self >= Self::Reviewer
    }
    pub fn can_edit(self) -> bool {
        self >= Self::Editor
    }
    pub fn can_manage_files(self) -> bool {
        self >= Self::Editor
    }
    pub fn can_manage_project(self) -> bool {
        self == Self::Owner
    }
    /// Reviewers always work in suggest mode: their text changes are
    /// recorded as proposals.
    pub fn forced_suggest_mode(self) -> bool {
        self == Self::Reviewer
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Reviewer => "reviewer",
            Self::Editor => "editor",
            Self::Owner => "owner",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ProjectRole::*;

    #[test]
    fn permission_matrix() {
        assert!(Viewer.can_read() && Viewer.can_compile());
        assert!(!Viewer.can_comment() && !Viewer.can_edit());
        assert!(Reviewer.can_comment() && Reviewer.can_suggest() && !Reviewer.can_edit());
        assert!(Reviewer.forced_suggest_mode() && !Editor.forced_suggest_mode());
        assert!(Editor.can_edit() && Editor.can_manage_files() && !Editor.can_manage_project());
        assert!(Owner.can_manage_project());
    }
}
