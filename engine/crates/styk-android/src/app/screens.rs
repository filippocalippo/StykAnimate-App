//! What the interface told the core's thread about its shell's screens: whether Settings, All tools and Home are open and
//! what each shows (a section or a search, the window of Home's projects). A page's facts are encoded only while it is
//! open, so a screen that is closed costs a turn nothing.

/// Settings, as `ShowSettings` set it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsScreen {
    pub shown: bool,
    pub section: String,
    pub query: String,
}

/// All tools, as `ShowTools` set it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolsScreen {
    pub shown: bool,
    pub query: String,
    /// The menu a long press opened: 0 none, 1 the selection's, 2 a project tab's (`menu_document`'s).
    pub menu: u8,
    pub menu_document: u64,
}

/// Home's list, as `HomeView` and `HomeWindow` set it.
#[derive(Clone, Debug, PartialEq)]
pub struct HomeScreen {
    pub scope: styk_core::home::Scope,
    pub query: String,
    pub first: u32,
    pub count: u32,
    /// The sheet Home asks with, if one is open.
    pub ask: Option<styk_core::overlay::dialog::Ask>,
    /// The id the next sheet takes.
    pub asks: u64,
}

impl Default for HomeScreen {
    fn default() -> HomeScreen {
        HomeScreen { scope: styk_core::home::Scope::All, query: String::new(), first: 0, count: 60, ask: None, asks: 0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screens {
    pub settings: SettingsScreen,
    pub tools: ToolsScreen,
    pub home: HomeScreen,
}
