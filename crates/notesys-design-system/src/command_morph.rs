//! Zero-heap-stack Command Morph navigation state.

const MAX_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    SearchDocuments,
    LibraryHome,
    RecentlyViewed,
    SavedForLater,
    Settings,
    SignOut,
    ToggleDarkMode,
    KeyboardShortcuts,
    HelpFaqs,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    Root,
    Pages,
}

#[derive(Clone, Copy)]
pub enum Target {
    Navigate(Scope),
    Run(Action),
}

#[derive(Clone, Copy)]
pub struct Command {
    pub id: CommandId,
    pub label: &'static str,
    pub hint: Option<&'static str>,
    pub target: Target,
}

pub const ROOT: &[Command] = &[
    Command {
        id: CommandId(1),
        label: "Search docs",
        hint: Some("/"),
        target: Target::Run(Action::SearchDocuments),
    },
    Command {
        id: CommandId(2),
        label: "Go to page",
        hint: None,
        target: Target::Navigate(Scope::Pages),
    },
    Command {
        id: CommandId(6),
        label: "Toggle dark mode",
        hint: Some("Theme"),
        target: Target::Run(Action::ToggleDarkMode),
    },
    Command {
        id: CommandId(7),
        label: "Keyboard shortcuts",
        hint: Some("Ctrl+/"),
        target: Target::Run(Action::KeyboardShortcuts),
    },
    Command {
        id: CommandId(8),
        label: "Help & FAQs",
        hint: None,
        target: Target::Run(Action::HelpFaqs),
    },
    Command {
        id: CommandId(5),
        label: "Log out",
        hint: None,
        target: Target::Run(Action::SignOut),
    },
];

pub const PAGES: &[Command] = &[
    Command {
        id: CommandId(3),
        label: "Home",
        hint: Some("Library"),
        target: Target::Run(Action::LibraryHome),
    },
    Command {
        id: CommandId(9),
        label: "Recently viewed",
        hint: None,
        target: Target::Run(Action::RecentlyViewed),
    },
    Command {
        id: CommandId(10),
        label: "Saved for later",
        hint: None,
        target: Target::Run(Action::SavedForLater),
    },
    Command {
        id: CommandId(4),
        label: "Settings",
        hint: None,
        target: Target::Run(Action::Settings),
    },
];

struct Level {
    scope: Scope,
    query: String,
    selected: Option<CommandId>,
}

impl Level {
    fn root() -> Self {
        Self {
            scope: Scope::Root,
            query: String::new(),
            selected: None,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    Navigated,
    Run(Action),
    Ignored,
    DepthLimit,
}

pub struct Palette {
    levels: [Level; MAX_DEPTH],
    depth: usize,
    open: bool,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            levels: std::array::from_fn(|_| Level::root()),
            depth: 0,
            open: false,
        }
    }
}

impl Palette {
    pub fn open(&mut self) {
        self.depth = 0;
        self.levels[0].scope = Scope::Root;
        self.levels[0].query.clear();
        self.levels[0].selected = None;
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn depth(&self) -> usize {
        self.depth
    }

    pub fn scope(&self) -> Scope {
        self.levels[self.depth].scope
    }

    pub fn query(&self) -> &str {
        &self.levels[self.depth].query
    }

    pub fn edit_query(&mut self, query: &str) {
        let level = &mut self.levels[self.depth];
        if level.query != query {
            level.query.clear();
            level.query.push_str(query);
            level.selected = None;
        }
    }

    pub fn selected_index(&self, visible: &[CommandId]) -> Option<usize> {
        if visible.is_empty() {
            return None;
        }
        let selected = self.levels[self.depth].selected;
        Some(
            selected
                .and_then(|id| visible.iter().position(|&v| v == id))
                .unwrap_or(0),
        )
    }

    pub fn move_selection(&mut self, visible: &[CommandId], forward: bool) {
        let Some(current) = self.selected_index(visible) else {
            return;
        };
        let next = if forward {
            (current + 1) % visible.len()
        } else if current == 0 {
            visible.len() - 1
        } else {
            current - 1
        };
        self.levels[self.depth].selected = Some(visible[next]);
    }

    pub fn activate(&mut self, command: Command, available: bool) -> Outcome {
        if !self.open || !available {
            return Outcome::Ignored;
        }
        match command.target {
            Target::Navigate(scope) => {
                if self.depth + 1 == MAX_DEPTH {
                    return Outcome::DepthLimit;
                }
                self.levels[self.depth].selected = Some(command.id);
                self.depth += 1;
                let level = &mut self.levels[self.depth];
                level.scope = scope;
                level.query.clear();
                level.selected = None;
                Outcome::Navigated
            }
            Target::Run(action) => {
                self.open = false;
                Outcome::Run(action)
            }
        }
    }

    pub fn back(&mut self) {
        if self.depth == 0 {
            self.open = false;
        } else {
            self.depth -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_restores_parent_query_and_selection() {
        let mut palette = Palette::default();
        palette.open();
        palette.edit_query("page");
        assert_eq!(palette.activate(ROOT[1], true), Outcome::Navigated);
        assert_eq!(palette.scope(), Scope::Pages);
        palette.edit_query("settings");
        palette.back();
        assert_eq!(palette.query(), "page");
        assert_eq!(palette.selected_index(&[ROOT[0].id, ROOT[1].id]), Some(1));
        palette.back();
        assert!(!palette.is_open());
    }

    #[test]
    fn action_dispatches_once_and_disabled_actions_stay_open() {
        let mut palette = Palette::default();
        palette.open();
        let logout = ROOT.iter().copied().find(|c| matches!(c.target, Target::Run(Action::SignOut)));
        assert!(logout.is_some());
        if let Some(cmd) = logout {
            assert_eq!(palette.activate(cmd, false), Outcome::Ignored);
        }
        assert!(palette.is_open());
        assert_eq!(palette.activate(ROOT[0], true), Outcome::Run(Action::SearchDocuments));
        assert_eq!(palette.activate(ROOT[0], true), Outcome::Ignored);
    }
}
