use crate::catalog::CatalogOrder;
use crate::localization::text as tr;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlideshowOrder {
    // Read compatibility only; never offered as a selectable rule.
    Stored,
    #[default]
    Name,
    Path,
    Modified,
    Created,
    Exif,
    Size,
    Random,
    Favorites,
}
impl SlideshowOrder {
    pub const ALL: [Self; 8] = [
        Self::Name,
        Self::Path,
        Self::Modified,
        Self::Created,
        Self::Exif,
        Self::Size,
        Self::Random,
        Self::Favorites,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Stored => tr("loading-sort-order"),
            Self::Name => tr("name"),
            Self::Path => tr("path"),
            Self::Modified => tr("date-modified"),
            Self::Created => tr("date-created"),
            Self::Exif => tr("date-taken-exif"),
            Self::Size => tr("size"),
            Self::Random => tr("random"),
            Self::Favorites => tr("favorites-first"),
        }
    }
    /// Resolve the retired option from existing metadata without changing the index.
    pub fn read_legacy(root: &std::path::Path) -> (Self, bool) {
        let Some((order, descending)) = crate::catalog::Catalog::open(root)
            .and_then(|db| db.stored_order())
            .ok()
            .flatten()
        else {
            return (Self::Name, false);
        };
        (
            match order {
                CatalogOrder::Name => Self::Name,
                CatalogOrder::Path => Self::Path,
                CatalogOrder::Modified => Self::Modified,
                CatalogOrder::Created => Self::Created,
                CatalogOrder::Exif => Self::Exif,
                CatalogOrder::Size => Self::Size,
                CatalogOrder::Shuffle => Self::Random,
                CatalogOrder::Favorites => Self::Favorites,
            },
            descending,
        )
    }
    pub fn catalog_order(self) -> Option<CatalogOrder> {
        Some(match self {
            Self::Stored => return None,
            Self::Name => CatalogOrder::Name,
            Self::Path => CatalogOrder::Path,
            Self::Modified => CatalogOrder::Modified,
            Self::Created => CatalogOrder::Created,
            Self::Exif => CatalogOrder::Exif,
            Self::Size => CatalogOrder::Size,
            Self::Random => CatalogOrder::Shuffle,
            Self::Favorites => CatalogOrder::Favorites,
        })
    }
}
