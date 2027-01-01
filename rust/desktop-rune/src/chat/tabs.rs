//! The tabs of a chat's middle column (`lib/chat-tabs.ts`): the conversation first, then one tab for
//! file diffs, one for files, one for commits and one for sub-agents, each showing what was last opened.

#[derive(Clone, Debug, PartialEq)]
pub enum Tab {
    Diff {
        /// As the list had it: absolute from a turn, relative to the worktree from the rail.
        path: String,
        /// Relative to the worktree where it is inside it.
        display: String,
        /// Only this turn's edits, with its 1-based number; None for every edit in the chat.
        turn: Option<(String, usize)>,
        /// What git says is uncommitted, rather than the edits the agent made.
        uncommitted: bool,
    },
    File { path: String, display: String, line: Option<u32> },
    Commit { sha: String, subject: String },
    /// A sub-agent's conversation, by the activity of the call that started it.
    Agent { id: String, title: String },
}

impl Tab {
    pub fn key(&self) -> String {
        match self {
            Self::Diff { display, uncommitted: true, .. } => format!("git/{display}"),
            Self::Diff { display, turn, .. } => format!("diff/{}/{display}", turn.as_ref().map_or("*", |t| &t.0)),
            Self::File { display, .. } => format!("file/{display}"),
            Self::Commit { sha, .. } => format!("commit/{sha}"),
            Self::Agent { id, .. } => format!("agent/{id}"),
        }
    }

    fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// What a diff tab says about its scope.
    pub fn scope(&self) -> Option<String> {
        match self {
            Self::Diff { uncommitted: true, .. } => Some("uncommitted".into()),
            Self::Diff { turn: None, .. } => Some("all turns".into()),
            Self::Diff { turn: Some((_, n)), .. } => Some(format!("turn {n}")),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatTabs {
    pub tabs: Vec<Tab>,
    /// None for the conversation, else a tab's key.
    pub active: Option<String>,
}

impl ChatTabs {
    pub fn active_tab(&self) -> Option<&Tab> {
        let key = self.active.as_ref()?;
        self.tabs.iter().find(|t| t.key() == *key)
    }

    /// Shows a tab in place of the open one of its kind, or at the end.
    pub fn show(&mut self, tab: Tab) {
        self.active = Some(tab.key());
        match self.tabs.iter().position(|t| t.same_kind(&tab)) {
            Some(at) => self.tabs[at] = tab,
            None => self.tabs.push(tab),
        }
    }

    pub fn select(&mut self, key: Option<&str>) {
        if key.is_none_or(|k| self.tabs.iter().any(|t| t.key() == k)) {
            self.active = key.map(str::to_owned);
        }
    }

    /// Closing the selected tab selects its left neighbour, or the conversation.
    pub fn close(&mut self, key: &str) {
        let Some(at) = self.tabs.iter().position(|t| t.key() == key) else { return };
        self.tabs.remove(at);
        if self.active.as_deref() == Some(key) {
            self.active = at.checked_sub(1).map(|i| self.tabs[i].key());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Tab {
        Tab::File { path: name.into(), display: name.into(), line: None }
    }

    #[test]
    fn one_tab_of_each_kind_and_closing_goes_left() {
        let mut t = ChatTabs::default();
        t.show(Tab::Commit { sha: "a".into(), subject: "x".into() });
        t.show(file("one"));
        t.show(file("two"));
        assert_eq!(t.tabs.len(), 2);
        assert_eq!(t.active_tab(), Some(&file("two")));
        t.close("file/two");
        assert_eq!(t.active.as_deref(), Some("commit/a"));
        t.close("commit/a");
        assert_eq!(t.active, None);
    }

    #[test]
    fn another_sub_agent_takes_the_one_agent_tab() {
        let agent = |id: &str| Tab::Agent { id: id.into(), title: id.into() };
        let mut t = ChatTabs::default();
        t.show(agent("a"));
        t.show(file("one"));
        t.show(agent("b"));
        assert_eq!(t.tabs, [agent("b"), file("one")]);
        assert_eq!(t.active.as_deref(), Some("agent/b"));
    }
}
