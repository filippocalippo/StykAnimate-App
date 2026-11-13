//! The quick actions under the Properties panel's target (`src/ui/quick-actions.mjs`): the selection's most used
//! commands, one row of tiles (a glyph over a short word), in groups separated by space. Each tile is a registry
//! command; holding Shift runs its `shift` command instead ("one step").
//!
//! [`actions`] is today's `resolveQuickActions` for the default entries (no pins yet): the context's commands in its
//! group order, at most five.

use crate::commands::CommandId;
use crate::i18n::Msg;

/// One tile of the row.
#[derive(Clone, Debug, PartialEq)]
pub struct QuickItem {
    pub command: CommandId,
    /// The command Shift runs instead ("one step", "the branch").
    pub shift: Option<CommandId>,
    pub icon: &'static str,
    /// The short word under the glyph.
    pub word: Msg,
    /// The accessible name and tooltip (the command's whole name, or the placement's own).
    pub label: Msg,
    /// The tile turns red on hover (`DANGER`).
    pub danger: bool,
    /// The group it sits in: groups are separated by space, never a divider.
    pub group: &'static str,
}

/// The most defaults a row shows (`QUICK_LIMITS.defaults`).
pub const LIMIT: usize = 5;

struct Entry {
    command: CommandId,
    contexts: &'static [&'static str],
    group: &'static str,
    word: Option<&'static str>,
    label: Option<&'static str>,
    shift: Option<CommandId>,
}

const FIGURES: &[&str] = &["figure", "figures", "text", "image"];
const FIGURES_AND_CLIP: &[&str] = &["figure", "figures", "text", "image", "movieclip"];

const fn entry(command: CommandId, contexts: &'static [&'static str], group: &'static str) -> Entry {
    Entry { command, contexts, group, word: None, label: None, shift: None }
}

/// `QUICK_ACTIONS`, in declaration order.
const ENTRIES: &[Entry] = &[
    entry(CommandId::Mirror, FIGURES, "flip"),
    Entry { label: Some("quick.flipLimb"), ..entry(CommandId::Mirror, &["joint"], "flip") },
    Entry { word: Some("quick.front"), shift: Some(CommandId::LayerUp), ..entry(CommandId::LayerFront, FIGURES, "order") },
    Entry { word: Some("quick.back"), shift: Some(CommandId::LayerDown), ..entry(CommandId::LayerBack, FIGURES, "order") },
    Entry { word: Some("quick.editClip"), ..entry(CommandId::MovieclipEdit, &["movieclip"], "clip") },
    Entry { word: Some("quick.makeUnique"), ..entry(CommandId::MovieclipUnique, &["movieclip"], "clip") },
    entry(CommandId::Duplicate, FIGURES_AND_CLIP, "edit"),
    entry(CommandId::Delete, FIGURES_AND_CLIP, "edit"),
    Entry { word: Some("quick.front"), shift: Some(CommandId::SelectionUp), ..entry(CommandId::SelectionFront, &["joint"], "order") },
    Entry { word: Some("quick.back"), shift: Some(CommandId::SelectionDown), ..entry(CommandId::SelectionBack, &["joint"], "order") },
    Entry { word: Some("quick.level"), ..entry(CommandId::CameraLevel, &["camera"], "frame") },
    Entry { word: Some("quick.center"), ..entry(CommandId::CameraCenter, &["camera"], "frame") },
    entry(CommandId::CameraReset, &["camera"], "reset"),
];

/// `QUICK_CONTEXTS`: each context's groups, in order.
fn groups(context: &str) -> &'static [&'static str] {
    match context {
        "figure" | "figures" | "text" | "image" => &["flip", "order", "edit"],
        "joint" => &["order", "flip"],
        "movieclip" => &["clip", "edit"],
        "camera" => &["frame", "reset", "motion"],
        _ => &[],
    }
}

/// `SHORT_WORD_KEYS`: the one short word under a glyph command's tile.
fn short_word(command: CommandId) -> Option<&'static str> {
    Some(match command {
        CommandId::Mirror => "quickActions.flip",
        CommandId::Duplicate => "common.duplicate",
        CommandId::Delete => "common.delete",
        CommandId::CameraReset => "common.reset",
        _ => return None,
    })
}

/// The context's row: its groups in order, then declaration order inside a group; at most [`LIMIT`].
pub fn actions(context: &str) -> Vec<QuickItem> {
    let order = groups(context);
    let mut rows: Vec<(usize, usize, &Entry)> = ENTRIES
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.contexts.contains(&context))
        .map(|(position, entry)| (order.iter().position(|group| *group == entry.group).unwrap_or(order.len()), position, entry))
        .collect();
    rows.sort_by_key(|(group, position, _)| (*group, *position));
    rows.into_iter()
        .take(LIMIT)
        .map(|(_, _, entry)| {
            let info = entry.command.info();
            let label = Msg::new(entry.label.unwrap_or(info.label));
            let word = entry.word.or_else(|| short_word(entry.command)).map(Msg::new).unwrap_or_else(|| label.clone());
            QuickItem { command: entry.command, shift: entry.shift, icon: info.icon.unwrap_or("circle"), word, label, danger: info.danger, group: entry.group }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_has_flip_front_back_duplicate_delete_in_three_groups() {
        let row = actions("figure");
        let commands: Vec<CommandId> = row.iter().map(|item| item.command).collect();
        assert_eq!(commands, [CommandId::Mirror, CommandId::LayerFront, CommandId::LayerBack, CommandId::Duplicate, CommandId::Delete]);
        let groups: Vec<&str> = row.iter().map(|item| item.group).collect();
        assert_eq!(groups, ["flip", "order", "order", "edit", "edit"]);
        let words: Vec<String> = row.iter().map(|item| crate::i18n::Presentation::english().text(&item.word)).collect();
        assert_eq!(words, ["Flip", "Front", "Back", "Duplicate", "Delete"]);
        assert!(row[4].danger && !row[0].danger);
        assert_eq!(row[1].shift, Some(CommandId::LayerUp));
    }

    #[test]
    fn a_joint_orders_before_it_flips_and_the_camera_has_its_own_row() {
        let joint: Vec<CommandId> = actions("joint").iter().map(|item| item.command).collect();
        assert_eq!(joint, [CommandId::SelectionFront, CommandId::SelectionBack, CommandId::Mirror]);
        let camera: Vec<CommandId> = actions("camera").iter().map(|item| item.command).collect();
        assert_eq!(camera, [CommandId::CameraLevel, CommandId::CameraCenter, CommandId::CameraReset]);
        assert!(actions("scene").is_empty());
    }

    #[test]
    fn every_word_and_label_is_in_the_catalogue() {
        for context in ["figure", "figures", "text", "image", "joint", "movieclip", "camera"] {
            for item in actions(context) {
                assert!(crate::i18n::has(&item.word.key), "{context}: {}", item.word.key);
                assert!(crate::i18n::has(&item.label.key), "{context}: {}", item.label.key);
            }
        }
    }
}
