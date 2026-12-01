//! Search and sort state for the installed applications view.

use crate::inventory::InstalledApp;
use std::cmp::Reverse;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Sort {
    #[default]
    Name,
    Publisher,
    Size,
}

#[derive(Default)]
pub(super) struct InventoryView {
    pub(super) query: String,
    pub(super) sort: Sort,
    pub(super) show_system: bool,
    visible: Option<Vec<usize>>,
}

impl InventoryView {
    pub(super) fn invalidate(&mut self) {
        self.visible = None;
    }

    pub(super) fn visible(&mut self, apps: &[InstalledApp]) -> &[usize] {
        self.visible.get_or_insert_with(|| {
            let mut rows: Vec<_> = apps
                .iter()
                .enumerate()
                .filter(|(_, app)| {
                    (self.show_system || !app.system_component) && app.matches(&self.query)
                })
                .map(|(index, _)| index)
                .collect();
            match self.sort {
                Sort::Name => rows.sort_by_cached_key(|index| apps[*index].name.to_lowercase()),
                Sort::Publisher => rows.sort_by_cached_key(|index| {
                    (
                        apps[*index].publisher.to_lowercase(),
                        apps[*index].name.to_lowercase(),
                    )
                }),
                Sort::Size => {
                    rows.sort_by_key(|index| Reverse(apps[*index].estimated_kib.unwrap_or(0)));
                }
            }
            rows
        })
    }
}
