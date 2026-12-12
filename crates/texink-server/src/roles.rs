use std::collections::BTreeSet;

use clap::ValueEnum;
use serde::Serialize;

/// A module that a `texink-server` process can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Every module below.
    All,
    /// REST API, uploads, imports, billing, admin API and static frontends.
    Api,
    /// Collaboration sockets and live documents.
    Collab,
    /// Compile scheduler and worker connections.
    Compile,
    /// MCP endpoint.
    Mcp,
    /// Background jobs.
    Jobs,
}

impl Role {
    pub const CONCRETE: [Role; 5] = [
        Role::Api,
        Role::Collab,
        Role::Compile,
        Role::Mcp,
        Role::Jobs,
    ];

    /// Replaces `all` with every concrete role and removes duplicates.
    pub fn expand(roles: &[Role]) -> BTreeSet<Role> {
        if roles.is_empty() || roles.contains(&Role::All) {
            return Self::CONCRETE.into_iter().collect();
        }
        roles.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Role;

    #[test]
    fn all_expands_to_every_module() {
        let roles = Role::expand(&[Role::All]);
        assert_eq!(roles.len(), Role::CONCRETE.len());
        assert!(!roles.contains(&Role::All));
    }

    #[test]
    fn explicit_roles_are_kept() {
        let roles = Role::expand(&[Role::Collab, Role::Api, Role::Collab]);
        assert_eq!(
            roles.into_iter().collect::<Vec<_>>(),
            vec![Role::Api, Role::Collab]
        );
    }
}
