use std::path::Path;

use kube::config::Kubeconfig;

/// One kubeconfig context as the picker lists it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ContextEntry {
    pub(super) name: String,
    pub(super) cluster: String,
}

/// Reads the kubeconfig the way `Kubernetes::connect` does: the given path, else the default
/// loading rules. `None` when none can be read.
pub(super) fn load(kubeconfig: Option<&Path>) -> Option<Kubeconfig> {
    match kubeconfig {
        Some(path) => Kubeconfig::read_from(path).ok(),
        None => Kubeconfig::read().ok(),
    }
}

/// The contexts of `kubeconfig` sorted by name, ignoring case.
pub(super) fn entries(kubeconfig: &Kubeconfig) -> Vec<ContextEntry> {
    let mut entries: Vec<_> = kubeconfig
        .contexts
        .iter()
        .map(|named| ContextEntry {
            name: named.name.clone(),
            cluster: named
                .context
                .as_ref()
                .map_or_else(|| "-".to_owned(), |context| context.cluster.clone()),
        })
        .collect();
    entries.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name))
    });
    entries
}

/// Indices of the entries whose name or cluster contains `filter`, ignoring case.
pub(super) fn matching(entries: &[ContextEntry], filter: &str) -> Vec<usize> {
    let needle = filter.trim().to_lowercase();
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            needle.is_empty()
                || entry.name.to_lowercase().contains(&needle)
                || entry.cluster.to_lowercase().contains(&needle)
        })
        .map(|(index, _)| index)
        .collect()
}

/// Why a context switch cannot start now, if it cannot.
pub(super) fn switch_refusal(
    mutations_in_flight: bool,
    initial_connect_done: bool,
) -> Option<&'static str> {
    if mutations_in_flight {
        Some("Wait for running changes to finish before switching context")
    } else if !initial_connect_done {
        Some("Still connecting; try again in a moment")
    } else {
        None
    }
}

pub(super) const SWITCHING_STATUS: &str = "Switching context; wait for it to finish";

/// What a finished connection attempt means, given the app's latest connect epoch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum ConnectionEvent {
    /// A result from an attempt that a newer one superseded.
    Stale,
    /// The connection made at startup.
    Initial,
    /// A context switch succeeded and is ready to commit.
    Switched,
    /// A context switch failed; the named context stays unused.
    SwitchFailed(String),
}

/// Which cluster connection a read-only content request (describe, YAML, events, inspector)
/// was issued on. It advances only when a context switch commits, so a result that arrives
/// for an older connection is recognised and dropped, while a failed switch drops nothing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct ContentEpoch(u64);

/// Connection bookkeeping. Every connect carries `epoch`, and only the latest one counts.
#[derive(Clone, Debug, Default)]
pub(super) struct Connection {
    pub(super) epoch: u64,
    /// The context a switch is connecting to.
    pub(super) pending: Option<String>,
    /// The startup connect has finished, whether it worked or not.
    pub(super) initial_done: bool,
    /// The connection content requests are issued on now.
    pub(super) content: ContentEpoch,
}

impl Connection {
    /// Starts a switch and returns the epoch its connect must carry.
    pub(super) fn begin_switch(&mut self, context: String) -> u64 {
        self.epoch += 1;
        self.pending = Some(context);
        self.epoch
    }

    /// A context switch is connecting. Every gate that must not run mid-switch asks this.
    pub(super) fn is_switching(&self) -> bool {
        self.pending.is_some()
    }

    /// Abandons the pending switch; its connect result is now stale. Returns whether there
    /// was one.
    pub(super) fn cancel_switch(&mut self) -> bool {
        self.epoch += 1;
        self.pending.take().is_some()
    }

    /// `cancel_switch` for callers that only act when a switch is pending.
    pub(super) fn cancel_switch_if_pending(&mut self) -> bool {
        self.is_switching() && self.cancel_switch()
    }

    /// Starts a fresh connect for the current context after the startup one failed.
    pub(super) fn begin_reconnect(&mut self) -> u64 {
        self.epoch += 1;
        self.pending = None;
        self.initial_done = false;
        self.epoch
    }

    /// Moves content requests to a new connection; results for the old one go stale.
    pub(super) fn advance_content(&mut self) {
        self.content = ContentEpoch(self.content.0 + 1);
    }

    pub(super) fn classify(&mut self, epoch: u64, succeeded: bool) -> ConnectionEvent {
        if epoch != self.epoch {
            return ConnectionEvent::Stale;
        }
        match (&self.pending, succeeded) {
            (None, _) => {
                self.initial_done = true;
                ConnectionEvent::Initial
            }
            (Some(_), true) => ConnectionEvent::Switched,
            (Some(_), false) => {
                ConnectionEvent::SwitchFailed(self.pending.take().unwrap_or_default())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kubeconfig() -> Kubeconfig {
        Kubeconfig::from_yaml(
            r"
apiVersion: v1
kind: Config
current-context: prod
clusters: []
users: []
contexts:
- name: prod
  context: {cluster: eks-prod, user: u}
- name: Dev
  context: {cluster: kind-dev, user: u}
- name: staging
  context: {cluster: eks-stage, user: u}
",
        )
        .unwrap()
    }

    #[test]
    fn entries_are_sorted_by_name_ignoring_case_with_their_cluster() {
        let found = entries(&kubeconfig());
        let pairs: Vec<_> = found
            .iter()
            .map(|e| (e.name.as_str(), e.cluster.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("Dev", "kind-dev"),
                ("prod", "eks-prod"),
                ("staging", "eks-stage")
            ]
        );
        assert!(entries(&Kubeconfig::default()).is_empty());
    }

    #[test]
    fn matching_filters_name_or_cluster_ignoring_case() {
        let found = entries(&kubeconfig());
        assert_eq!(matching(&found, ""), [0, 1, 2]);
        assert_eq!(matching(&found, "  "), [0, 1, 2]);
        assert_eq!(matching(&found, "DEV"), [0]);
        assert_eq!(matching(&found, "eks"), [1, 2]);
        assert_eq!(matching(&found, "stage"), [2]);
        assert!(matching(&found, "nothing").is_empty());
    }

    #[test]
    fn refusals_follow_the_guards_in_order() {
        assert!(
            switch_refusal(true, true)
                .unwrap()
                .contains("running changes")
        );
        assert!(
            switch_refusal(false, false)
                .unwrap()
                .contains("Still connecting")
        );
        assert_eq!(switch_refusal(false, true), None);
    }

    #[test]
    fn switching_is_one_predicate_that_cancel_and_reconnect_both_clear() {
        let mut connection = Connection::default();
        assert!(!connection.is_switching());
        let switch = connection.begin_switch("a".into());
        assert!(connection.is_switching());
        assert!(connection.cancel_switch());
        assert!(!connection.is_switching());
        assert_eq!(connection.classify(switch, true), ConnectionEvent::Stale);
        assert!(!connection.cancel_switch());
        connection.initial_done = true;
        let epoch = connection.begin_reconnect();
        assert!(!connection.initial_done);
        assert_eq!(connection.classify(epoch, false), ConnectionEvent::Initial);
        assert!(connection.initial_done);
    }

    #[test]
    fn only_the_latest_epoch_counts() {
        let mut connection = Connection::default();
        assert_eq!(connection.classify(0, true), ConnectionEvent::Initial);
        assert!(connection.initial_done);

        let first = connection.begin_switch("a".into());
        let second = connection.begin_switch("b".into());
        assert_ne!(first, second);
        assert_eq!(connection.classify(first, true), ConnectionEvent::Stale);
        assert_eq!(connection.classify(0, true), ConnectionEvent::Stale);
        assert_eq!(connection.pending.as_deref(), Some("b"));
        assert_eq!(connection.classify(second, true), ConnectionEvent::Switched);

        let third = connection.begin_switch("c".into());
        assert_eq!(
            connection.classify(third, false),
            ConnectionEvent::SwitchFailed("c".into())
        );
        assert_eq!(connection.pending, None);
    }
}
