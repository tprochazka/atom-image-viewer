use crate::catalog::CatalogOrder;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlideshowOrder {
    #[default]
    Stored,
    Name,
    Modified,
    Created,
    Exif,
    Size,
    Random,
    Favorites,
}
impl SlideshowOrder {
    pub const ALL: [Self; 8] = [
        Self::Stored,
        Self::Name,
        Self::Modified,
        Self::Created,
        Self::Exif,
        Self::Size,
        Self::Random,
        Self::Favorites,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Stored => "Uložené pořadí",
            Self::Name => "Název",
            Self::Modified => "Datum změny",
            Self::Created => "Vytvoření souboru",
            Self::Exif => "Pořízení (EXIF)",
            Self::Size => "Velikost",
            Self::Random => "Náhodně",
            Self::Favorites => "Oblíbené nejdřív",
        }
    }
    pub fn catalog_order(self) -> Option<CatalogOrder> {
        Some(match self {
            Self::Stored => return None,
            Self::Name => CatalogOrder::Name,
            Self::Modified => CatalogOrder::Modified,
            Self::Created => CatalogOrder::Created,
            Self::Exif => CatalogOrder::Exif,
            Self::Size => CatalogOrder::Size,
            Self::Random => CatalogOrder::Shuffle,
            Self::Favorites => CatalogOrder::Favorites,
        })
    }
}
