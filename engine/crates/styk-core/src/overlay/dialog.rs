//! The generic ask: a prompt (a name to type), a confirmation, or a choice among options, with its words in the interface's
//! language, its validation by the owner's rules and today's messages, so an interface draws the sheet and builds no rule.
//! An owner opens an [`Ask`] for a [`Purpose`]; the interface answers ([`Answer`]); [`check`] says whether the answer is
//! accepted (what to do) or refused (the message to show under the field, the sheet staying open).
//!
//! Home's folders are the first owner: New folder, Rename folder (today's `home.folder.*` sheets and the project list's
//! refusals) and Delete folder.

use crate::i18n::{Msg, Presentation};
use crate::shell::library::{Library, Refusal, MAX_FOLDERS, MAX_FOLDER_NAME};

/// What an ask is for: what an accepted answer does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// A new folder on Home.
    NewFolder,
    /// Renaming this folder.
    RenameFolder(String),
    /// Deleting this folder (its projects stay).
    DeleteFolder(String),
}

/// The kind of sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A line of text: its value to start from and the most characters it takes.
    Prompt { value: String, max: usize },
    /// Yes or no; `danger` when yes removes something.
    Confirm { danger: bool },
    /// One of these options.
    Choose { options: Vec<String> },
}

impl Kind {
    /// As it crosses to an interface: 0 a prompt, 1 a confirmation, 2 a choice.
    pub fn code(&self) -> u8 {
        match self {
            Kind::Prompt { .. } => 0,
            Kind::Confirm { .. } => 1,
            Kind::Choose { .. } => 2,
        }
    }
}

/// An open ask, its words in the interface's language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub id: u64,
    pub purpose: Purpose,
    pub kind: Kind,
    pub title: String,
    /// The field's label, or the confirmation's sentence.
    pub text: String,
    /// The button that accepts.
    pub confirm: String,
    pub cancel: String,
    /// Why the last answer was refused, under the field; empty until one was.
    pub error: String,
}

/// What the person answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Text(String),
    Confirmed,
    Chosen(usize),
    Cancelled,
}

/// What an accepted answer does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Accepted {
    CreateFolder(String),
    RenameFolder { from: String, to: String },
    DeleteFolder(String),
    /// Cancelled: nothing.
    Nothing,
}

/// A refusal of the project list as today's message, with its words filled in.
pub fn refusal_message(refusal: Refusal, name: &str) -> Msg {
    let message = Msg::new(refusal.message_key());
    match refusal {
        Refusal::FolderExists => message.with("value", name.to_string()),
        Refusal::TooManyFolders => message.with("count", MAX_FOLDERS),
        _ => message,
    }
}

/// The ask for `purpose`, in the interface's language.
pub fn open(id: u64, purpose: Purpose, presentation: &Presentation) -> Ask {
    let text = |key: &'static str| presentation.text(&Msg::new(key));
    let (kind, title, label, confirm) = match &purpose {
        Purpose::NewFolder => (Kind::Prompt { value: String::new(), max: MAX_FOLDER_NAME }, text("home.folder.newTitle"), text("home.folder.name"), text("home.folder.create")),
        Purpose::RenameFolder(name) => (Kind::Prompt { value: name.clone(), max: MAX_FOLDER_NAME }, text("home.folder.renameTitle"), text("home.folder.name"), text("home.folder.rename")),
        Purpose::DeleteFolder(name) => (Kind::Confirm { danger: true }, text("home.folder.delete"), presentation.text(&Msg::new("native.home.deleteFolderText").with("name", name.clone())), text("home.folder.delete")),
    };
    Ask { id, purpose, kind, title, text: label, confirm, cancel: text("common.cancel"), error: String::new() }
}

/// Whether `answer` is accepted for `ask` against the list as it is now: what it does, or the message refusing it (the
/// owner's rules, today's words). A cancel is always accepted and does nothing.
pub fn check(ask: &Ask, answer: &Answer, library: &Library) -> Result<Accepted, Msg> {
    if *answer == Answer::Cancelled {
        return Ok(Accepted::Nothing);
    }
    match (&ask.purpose, answer) {
        (Purpose::NewFolder, Answer::Text(name)) => library.clone().create_folder(name).map(Accepted::CreateFolder).map_err(|refusal| refusal_message(refusal, name.trim())),
        (Purpose::RenameFolder(from), Answer::Text(name)) => {
            library.clone().rename_folder(from, name).map(|to| Accepted::RenameFolder { from: from.clone(), to }).map_err(|refusal| refusal_message(refusal, name.trim()))
        }
        (Purpose::DeleteFolder(name), Answer::Confirmed) => Ok(Accepted::DeleteFolder(name.clone())),
        _ => Err(Msg::new("native.operationFailed")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folders_name_is_checked_by_the_lists_rules_with_todays_messages() {
        let presentation = Presentation::english();
        let library = Library { projects: Vec::new(), folders: vec!["Practice".into()] };
        let new = open(1, Purpose::NewFolder, &presentation);
        assert_eq!((new.title.as_str(), new.text.as_str(), new.confirm.as_str(), new.kind.code()), ("New folder", "Name", "Create", 0));
        let refused = |answer: &str| presentation.text(&check(&new, &Answer::Text(answer.into()), &library).unwrap_err());
        assert_eq!(refused("   "), "Give the folder a name.");
        // A name that exists is that folder, as today's project list answers (`desktop/project-library.cjs`).
        assert_eq!(check(&new, &Answer::Text("practice".into()), &library), Ok(Accepted::CreateFolder("Practice".into())));
        assert_eq!(check(&new, &Answer::Text("  Clients  ".into()), &library), Ok(Accepted::CreateFolder("Clients".into())));
        let rename = open(2, Purpose::RenameFolder("Practice".into()), &presentation);
        assert_eq!(rename.kind, Kind::Prompt { value: "Practice".into(), max: MAX_FOLDER_NAME });
        assert_eq!(check(&rename, &Answer::Text("Drills".into()), &library), Ok(Accepted::RenameFolder { from: "Practice".into(), to: "Drills".into() }));
        assert!(check(&rename, &Answer::Text(String::new()), &library).is_err());
        let delete = open(3, Purpose::DeleteFolder("Practice".into()), &presentation);
        assert_eq!(delete.kind, Kind::Confirm { danger: true });
        assert!(delete.text.contains("Practice"));
        assert_eq!(check(&delete, &Answer::Confirmed, &library), Ok(Accepted::DeleteFolder("Practice".into())));
        assert_eq!(check(&delete, &Answer::Cancelled, &library), Ok(Accepted::Nothing));
        let full = Library { projects: Vec::new(), folders: (0..MAX_FOLDERS).map(|i| format!("F{i}")).collect() };
        assert_eq!(presentation.text(&check(&new, &Answer::Text("One more".into()), &full).unwrap_err()), format!("There can be at most {MAX_FOLDERS} folders."));
    }
}
