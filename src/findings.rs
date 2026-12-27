use std::{path::Path, sync::Arc};

use crate::{
    changes::Comparison,
    nix::{Holdings, Nix},
    tree::{Move, Tree},
};

pub struct Findings {
    pub tree: Arc<Tree>,
    pub comparison: Comparison,
    pub nix: Nix,
}

impl Findings {
    pub fn after(
        &self,
        moves: &[Move],
        restored: &[(String, String)],
        home: &Path,
        holdings: Option<&Result<Arc<Holdings>, String>>,
    ) -> Self {
        let (mut tree, renumbering) = self.tree.after(moves, restored, home);
        let comparison = match &self.comparison {
            Comparison::Pending => Comparison::Pending,
            Comparison::Missing => Comparison::Missing,
            Comparison::Found(changes) => {
                Comparison::Found(changes.after(moves, &tree, &renumbering))
            }
        };
        let nix = match &self.nix {
            Nix::Pending => Nix::Pending,
            Nix::Absent => Nix::Absent,
            Nix::Unknown(reason) => Nix::Unknown(reason.clone()),
            Nix::Found(store) => match holdings {
                Some(Ok(holdings)) => {
                    let store = store.now(holdings, &tree, |_| true);
                    tree.mark_reclaimable(store.reclaimable());
                    Nix::Found(store)
                }
                Some(Err(reason)) => Nix::Unknown(reason.clone()),
                None => Nix::Found(store.renumbered(&renumbering)),
            },
        };
        Self {
            tree: Arc::new(tree),
            comparison,
            nix,
        }
    }
}
