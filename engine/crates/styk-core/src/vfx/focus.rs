//! Stable engine-free identities shared by the overlay owner and views.
use super::{
    Panel,
    model::{CatalogueMode, Focus},
};
use crate::focus::{FocusId, HistoryOwner, InputRole};
pub(crate) fn menu_action(index: usize) -> FocusId {
    FocusId(0x564d_0000_0000_0000 + index as u64)
}
pub(crate) fn focus(
    key: impl std::hash::Hash,
    role: InputRole,
    field: Option<crate::field::Role>,
) -> Focus {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    "vfx".hash(&mut h);
    key.hash(&mut h);
    Focus {
        id: FocusId(0x5650_0000_0000_0000 | (h.finish() & 0x0000_ffff_ffff_ffff)),
        role,
        history: HistoryOwner::Vfx,
        field,
    }
}

impl Panel {
    pub fn catalogue_search_focus(&self) -> FocusId {
        focus(
            "catalogue-search",
            InputRole::Text,
            Some(crate::field::Role::Search),
        )
        .id
    }
    pub fn catalogue_tab_focus(&self, mode: CatalogueMode) -> FocusId {
        focus(format!("catalogue-{mode:?}"), InputRole::None, None).id
    }
    pub fn catalogue_category_focus(&self, category: &str) -> FocusId {
        focus(("catalogue-category", category), InputRole::Select, None).id
    }
    pub fn channel_focus(&self, clip: &str, property: &str) -> FocusId {
        focus((clip, property), InputRole::Checkbox, None).id
    }
    pub fn channel_only_focus(&self, clip: &str, property: &str) -> FocusId {
        focus(("channel-only", clip, property), InputRole::None, None).id
    }
    pub fn channel_group_focus(&self, clip: &str, effect: &str) -> FocusId {
        focus(("channel-group", clip, effect), InputRole::Checkbox, None).id
    }
    pub fn channel_tool_focus(&self, clip: &str, tool: &str) -> FocusId {
        focus(("channel-tool", clip, tool), InputRole::None, None).id
    }
    pub fn channel_search_focus(&self) -> FocusId {
        focus(
            "channel-search",
            InputRole::Text,
            Some(crate::field::Role::Search),
        )
        .id
    }
    pub fn preset_name_focus(&self) -> FocusId {
        focus(
            "preset-name",
            InputRole::Text,
            Some(crate::field::Role::DialogLine),
        )
        .id
    }
    pub fn popup_placement(
        &self,
        size: crate::overlay::placement::Size,
        viewport: crate::overlay::placement::Size,
    ) -> Option<crate::overlay::placement::Positioned> {
        self.model().popup.as_ref().map(|popup| {
            crate::overlay::placement::compute(popup.anchor, size, viewport, Default::default())
        })
    }
}
