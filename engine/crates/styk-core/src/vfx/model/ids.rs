//! Disjoint VFX control slots. A row reserves room for all 16 members and their fields.
//! Views consume model identities and never set bits on a hash or derive sibling controls.
use super::*;
const BASE: u64 = 0x5646_0000_0000_0000;
pub const MAX_FIELDS: usize = 128;
pub const MAX_MEMBERS: usize = 16;
pub const MAX_ACTIONS: usize = 64;
pub const ROW: u16 = 0;
pub const RENAME: u16 = 1;
pub const DRAG: u16 = 2;
pub const AIM_PICK: u16 = 3;
pub const AIM_CLEAR: u16 = 4;
pub const INPUT: u16 = 0;
pub const SCRUB: u16 = 1;
pub const SLIDER: u16 = 2;
pub const KEY: u16 = 3;

/// `row` is the top-level ordinal before viewport slicing; `member` is 0 for its owner,
/// or 1..=16 for a member. The host settles drafts before a different row window lands.
pub fn control(row: u32, member: u8, control: u16) -> FocusId {
    FocusId(BASE + (u64::from(row) << 16) + u64::from(member) * 2048 + u64::from(control))
}
pub fn field(row: u32, member: u8, field: u8, part: u16) -> FocusId {
    control(row, member, 32 + u16::from(field) * 4 + part)
}
pub fn action(row: u32, member: u8, action: u8) -> FocusId {
    control(row, member, 1024 + u16::from(action))
}
pub(crate) fn focus(id: FocusId, role: InputRole, field: Option<Role>) -> Focus {
    Focus {
        id,
        role,
        field,
        history: HistoryOwner::Vfx,
    }
}
pub(crate) fn assign(row: &mut EffectRow, ordinal: u32, member: u8) {
    row.focus.id = control(ordinal, member, ROW);
    row.rename_focus = focus(
        control(ordinal, member, RENAME),
        InputRole::Text,
        Some(Role::SingleLine),
    );
    row.drag_focus = focus(control(ordinal, member, DRAG), InputRole::None, None);
    for (index, action_model) in row.actions.iter_mut().enumerate() {
        action_model.focus.id = action(ordinal, member, index as u8);
    }
    for (index, value) in row
        .fields
        .iter_mut()
        .chain(
            row.timing
                .iter_mut()
                .flat_map(|t| t.start.iter_mut().chain(t.duration.iter_mut())),
        )
        .enumerate()
    {
        value.focus.id = field(ordinal, member, index as u8, INPUT);
        value.scrub_focus = focus(
            field(ordinal, member, index as u8, SCRUB),
            InputRole::None,
            None,
        );
        value.slider_focus = focus(
            field(ordinal, member, index as u8, SLIDER),
            InputRole::None,
            None,
        );
        value.key_focus = focus(
            field(ordinal, member, index as u8, KEY),
            InputRole::None,
            None,
        );
    }
    if let Some(aim) = &mut row.aim {
        aim.pick_focus = focus(control(ordinal, member, AIM_PICK), InputRole::None, None);
        aim.clear_focus = focus(control(ordinal, member, AIM_CLEAR), InputRole::None, None);
    }
    for (index, value) in row.members.iter_mut().enumerate() {
        assign(value, ordinal, index as u8 + 1);
    }
}
