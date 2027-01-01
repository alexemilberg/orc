//! What the command palette lists for what is typed (`lib/palette.ts`).

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Group {
    Chat,
    Chats,
    Projects,
    Actions,
}

impl Group {
    pub fn title(self, searching: bool) -> &'static str {
        match self {
            Self::Chat => "This chat",
            Self::Chats if searching => "Chats",
            Self::Chats => "Recent chats",
            Self::Projects => "Projects",
            Self::Actions => "Actions",
        }
    }
}

/// How an entry is found and ranked.
#[derive(Clone, Debug)]
pub struct Rank {
    pub group: Group,
    /// Also searched, weaker than the label.
    pub keywords: Vec<String>,
    /// Shown with nothing typed.
    pub when_empty: bool,
    /// Lower goes first within the group, before the match score: open, archived, done chats.
    pub tier: u8,
    /// Newer goes first when all else is equal.
    pub recency: i64,
}

/// Higher is better; None when some word is missing. Each keyword is tested on its own.
pub fn score(label: &str, keywords: &[String], words: &[String]) -> Option<u32> {
    let label = label.to_lowercase();
    words.iter().try_fold(0, |sum, w| {
        let hit = if label.starts_with(w) {
            3
        } else if label.contains(w) {
            2
        } else if keywords.iter().any(|k| k.to_lowercase().contains(w)) {
            1
        } else {
            return None;
        };
        Some(sum + hit)
    })
}

/// With nothing typed, this chat's actions come first; while searching, chats do, so a chat's name and Enter opens it.
pub fn filter<T>(entries: Vec<T>, query: &str, label: impl Fn(&T) -> &str, rank: impl Fn(&T) -> &Rank) -> Vec<T> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let (order, chats) = if words.is_empty() {
        ([Group::Chat, Group::Chats, Group::Projects, Group::Actions], 5)
    } else {
        ([Group::Chats, Group::Chat, Group::Projects, Group::Actions], 8)
    };
    let mut found: Vec<(usize, u32, T)> = entries
        .into_iter()
        .filter_map(|e| {
            let r = rank(&e);
            let score = if words.is_empty() { r.when_empty.then_some(0) } else { score(label(&e), &r.keywords, &words) }?;
            Some((order.iter().position(|g| *g == r.group)?, score, e))
        })
        .collect();
    found.sort_by_key(|(group, score, e)| (*group, rank(e).tier, std::cmp::Reverse((*score, rank(e).recency))));
    let mut listed = 0;
    found.retain(|(group, ..)| {
        let chat = order[*group] == Group::Chats;
        listed += usize::from(chat);
        !chat || listed <= chats
    });
    found.into_iter().map(|(.., e)| e).collect()
}

/// The row to highlight: the same one as before if it is still listed, else the first.
pub fn keep_active<'a>(mut ids: impl Iterator<Item = &'a str> + Clone, active: Option<&str>) -> Option<&'a str> {
    ids.clone().find(|id| Some(*id) == active).or_else(|| ids.next())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn needs_every_word_and_ranks_label_hits_above_keyword_hits() {
        let s = |k: &[&str], w: &[&str]| score("Fix login bug", &words(k), &words(w));
        assert_eq!(s(&["web"], &["login"]), Some(2));
        assert_eq!(s(&["web"], &["fix", "web"]), Some(4));
        assert_eq!(s(&["web"], &["fix", "api"]), None);
        assert_eq!(s(&["web", "main"], &["b m"]), None, "not across two keywords");
    }

    #[test]
    fn filters_and_orders_by_group_tier_score_and_recency() {
        let e = |id, group, label, keywords: &[&str], when_empty, tier, recency| (id, label, Rank { group, keywords: words(keywords), when_empty, tier, recency });
        let ids = |q: &str| -> Vec<&str> {
            let all = vec![
                e("settings", Group::Actions, "Open settings", &[], false, 0, 0),
                e("done", Group::Chat, "Mark chat as done", &[], true, 0, 0),
                e("c1", Group::Chats, "Fix login bug", &["api"], true, 0, 1),
                e("c2", Group::Chats, "Login page polish", &["web"], true, 0, 2),
                e("c3", Group::Chats, "Old login thing", &[], false, 2, 0),
                e("web", Group::Projects, "web", &[], false, 0, 0),
            ];
            filter(all, q, |e| e.1, |e| &e.2).into_iter().map(|e| e.0).collect()
        };
        assert_eq!(ids(""), ["done", "c2", "c1"]);
        assert_eq!(ids("login"), ["c2", "c1", "c3"]);
        assert_eq!(ids("web"), ["c2", "web"]);
        assert_eq!(ids("done"), ["done"]);
        assert_eq!(ids("settings"), ["settings"]);
    }

    #[test]
    fn keeps_the_highlight_while_its_entry_is_listed() {
        assert_eq!(keep_active(["a", "b"].into_iter(), Some("b")), Some("b"));
        assert_eq!(keep_active(["a", "b"].into_iter(), Some("gone")), Some("a"));
        assert_eq!(keep_active([].into_iter(), Some("a")), None);
    }
}
