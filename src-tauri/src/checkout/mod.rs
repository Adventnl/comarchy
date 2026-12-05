pub(crate) mod actions;
pub(crate) mod branches;
pub(crate) mod explorer;
pub(crate) mod git;
mod paths;
mod protection;
pub(crate) mod status;
pub(crate) mod watch;
pub(crate) mod worktrees;

#[cfg(test)]
mod tests;

pub(crate) use branches::require_agent_branch;

pub(crate) use protection::{CheckoutLease, CheckoutState};
