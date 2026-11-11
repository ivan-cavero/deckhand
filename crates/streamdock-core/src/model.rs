//! Physical layout of a Stream Dock model: which logical control maps to which
//! panel position, display id, and image size.

use std::fmt;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// USB vendor id of the Stream Dock family.
pub const VENDOR_ID: u16 = 0x6603;
/// USB product id of the 293SV3.
pub const PRODUCT_ID_293SV3: u16 = 0x1014;
// `0x1005` is the StreamDock293V3, a different model: 800x480 canvas, 112x112
// keys, 180-degree rotation (vendor SDK, `StreamDock293V3`). It is not this
// panel and must not match here.

/// Vendor-defined HID usage page used by the Stream Dock family.
pub const USAGE_PAGE: u16 = 0xFFA0;
/// Usage id of the vendor-defined control interface.
pub const USAGE_ID: u16 = 1;

/// Rows of the main LCD grid.
pub const MAIN_ROWS: usize = 3;
/// Columns of the main LCD grid.
pub const MAIN_COLUMNS: usize = 5;
/// Addressable keys in the main grid.
pub const MAIN_KEY_COUNT: usize = MAIN_ROWS * MAIN_COLUMNS;
/// Cells in the status strip.
pub const SIDE_CELL_COUNT: usize = 3;
/// Every addressable control: the 15 main keys plus the 3 status cells.
pub const TOTAL_CONTROLS: usize = MAIN_KEY_COUNT + SIDE_CELL_COUNT;

/// Square pixel size of one panel.
///
/// Only the model can name a valid size; the constructor is crate-private so a
/// zero or nonsense size cannot reach the encoder from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct PanelSize {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl PanelSize {
    /// Both dimensions must be non-zero: a zero panel cannot be resized into.
    const fn new(width: u32, height: u32) -> Self {
        debug_assert!(width > 0 && height > 0, "panel dimensions must be non-zero");
        Self { width, height }
    }
}

impl fmt::Display for PanelSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// Position of a control in the on-screen mirror: main keys use columns 0..5,
/// and the status cells use column 5 with one row each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct Position {
    /// Zero-based row. Status cells use one row each.
    pub row: usize,
    /// Zero-based column. Status cells use column [`MAIN_COLUMNS`].
    pub column: usize,
}

impl Position {
    /// Positions come from [`Model::cell`]; building one by hand would let a
    /// control claim a grid cell that does not exist.
    const fn new(row: usize, column: usize) -> Self {
        Self { row, column }
    }
}

/// One addressable control on a panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct Cell {
    /// Zero-based index over the whole panel, row-major for the main grid.
    pub logical: usize,
    /// Place on the on-screen mirror.
    pub position: Position,
    /// Id used by `BAT`, `CLE`, and the input reports.
    pub output_id: u8,
    /// Image size the firmware accepts for this control.
    pub size: PanelSize,
    /// True for the right-hand status strip.
    pub side: bool,
}

/// A physical Stream Dock model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub enum Model {
    /// Mirabox / HotSpot Stream Dock 293SV3.
    ///
    /// 15 main LCD keys in a 5x3 grid plus a status bar split into three
    /// 80x80 cells on the right-hand edge.
    StreamDock293Sv3,
}

/// The only model this crate currently drives.
pub const MODEL_293SV3: Model = Model::StreamDock293Sv3;

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Main keys are wired in columns from right to left: id 13 is the top-left
/// key and id 3 is the bottom-right key. The status strip uses ids 16, 17 and
/// 18 from top to bottom. Verified against the hardware in
/// `research/notes/input-2026-11-11.md`.
const OUTPUT_MAP: [u8; TOTAL_CONTROLS] = [
    13, 10, 7, 4, 1, // row 0
    14, 11, 8, 5, 2, // row 1
    15, 12, 9, 6, 3, // row 2
    16, 17, 18, // side cells, top to bottom
];

/// Inverse of [`OUTPUT_MAP`], indexed by `key_id - 1`.
const INPUT_MAP: [u8; TOTAL_CONTROLS] =
    [4, 9, 14, 3, 8, 13, 2, 7, 12, 1, 6, 11, 0, 5, 10, 15, 16, 17];

const MAIN_KEY_SIZE: PanelSize = PanelSize::new(95, 95);
const SIDE_CELL_SIZE: PanelSize = PanelSize::new(80, 80);

impl Model {
    /// Match a USB vendor/product pair against the supported models.
    #[must_use]
    pub fn from_ids(vendor_id: u16, product_id: u16) -> Option<Self> {
        match (vendor_id, product_id) {
            (VENDOR_ID, PRODUCT_ID_293SV3) => Some(Self::StreamDock293Sv3),
            _ => None,
        }
    }

    /// Human-readable model name, e.g. `Stream Dock 293SV3`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::StreamDock293Sv3 => "Stream Dock 293SV3",
        }
    }
    /// USB vendor id this model enumerates as.
    #[must_use]
    pub fn vendor_id(self) -> u16 {
        match self {
            Self::StreamDock293Sv3 => VENDOR_ID,
        }
    }

    /// USB product id this model enumerates as.
    #[must_use]
    pub fn product_id(self) -> u16 {
        match self {
            Self::StreamDock293Sv3 => PRODUCT_ID_293SV3,
        }
    }

    /// HID usage page of the interface that carries this protocol.
    #[must_use]
    pub fn usage_page(self) -> u16 {
        match self {
            Self::StreamDock293Sv3 => USAGE_PAGE,
        }
    }

    /// HID usage id of the interface that carries this protocol.
    #[must_use]
    pub fn usage_id(self) -> u16 {
        match self {
            Self::StreamDock293Sv3 => USAGE_ID,
        }
    }

    /// Number of addressable controls: the main grid plus the status strip.
    #[must_use]
    pub fn key_count(self) -> usize {
        TOTAL_CONTROLS
    }

    /// True when `logical` addresses one of the three status cells.
    #[must_use]
    pub fn is_side(self, logical: usize) -> bool {
        (MAIN_KEY_COUNT..TOTAL_CONTROLS).contains(&logical)
    }

    /// Zero-based index 0..=2 when `logical` points at the status strip.
    #[must_use]
    pub fn side_index(self, logical: usize) -> Option<usize> {
        logical
            .checked_sub(MAIN_KEY_COUNT)
            .filter(|index| *index < SIDE_CELL_COUNT)
    }

    /// Logical index for a main-grid cell. The status strip is not part of the
    /// grid and has no row/column address.
    #[must_use]
    pub fn logical(self, row: usize, column: usize) -> Option<usize> {
        if row >= MAIN_ROWS || column >= MAIN_COLUMNS {
            return None;
        }
        Some(row * MAIN_COLUMNS + column)
    }

    /// Everything the panel needs to know about one control.
    ///
    /// Returns `None` for an index outside `0..key_count()`.
    #[must_use]
    pub fn cell(self, logical: usize) -> Option<Cell> {
        let output_id = *OUTPUT_MAP.get(logical)?;
        let position = if logical < MAIN_KEY_COUNT {
            Position::new(logical / MAIN_COLUMNS, logical % MAIN_COLUMNS)
        } else {
            Position::new(self.side_index(logical)?, MAIN_COLUMNS)
        };
        Some(Cell {
            logical,
            position,
            output_id,
            size: Model::panel_size(logical)?,
            side: self.is_side(logical),
        })
    }

    /// Every control in logical order.
    pub fn cells(self) -> impl Iterator<Item = Cell> + use<> {
        (0..self.key_count()).filter_map(move |logical| self.cell(logical))
    }

    /// Logical position of a control, if `logical` is in range.
    #[must_use]
    pub fn position(self, logical: usize) -> Option<Position> {
        self.cell(logical).map(|cell| cell.position)
    }

    /// Image size accepted by the device for a logical control.
    ///
    /// The three cells in the right-hand strip are 80x80; the 15 main keys are
    /// 95x95. The firmware expects the JPEG in the panel's native orientation,
    /// which [`crate::image_util::prepare_for_panel`] handles.
    ///
    /// Returns `None` for an index outside `0..key_count()`, so a bad index
    /// cannot be painted at a plausible-looking size.
    #[must_use]
    pub fn image_size(self, logical: usize) -> Option<PanelSize> {
        Model::panel_size(logical)
    }

    /// Size rule itself, without the index check that [`Model::cell`] already
    /// performed.
    fn panel_size(logical: usize) -> Option<PanelSize> {
        match logical {
            0..MAIN_KEY_COUNT => Some(MAIN_KEY_SIZE),
            MAIN_KEY_COUNT..TOTAL_CONTROLS => Some(SIDE_CELL_SIZE),
            _ => None,
        }
    }

    /// Display id used by `BAT`/`CLE` for a logical control.
    #[must_use]
    pub fn output_id(self, logical: usize) -> Option<u8> {
        OUTPUT_MAP.get(logical).copied()
    }

    /// Logical control for an id reported by the device.
    #[must_use]
    pub fn logical_from_input(self, input_id: u8) -> Option<usize> {
        let index = input_id.checked_sub(1)?;
        INPUT_MAP.get(usize::from(index)).copied().map(usize::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_grid_is_row_major() {
        let model = MODEL_293SV3;
        assert_eq!(model.position(0), Some(Position::new(0, 0)));
        assert_eq!(model.position(4), Some(Position::new(0, 4)));
        assert_eq!(model.position(14), Some(Position::new(2, 4)));
        assert_eq!(model.position(15), Some(Position::new(0, 5)));
        assert_eq!(model.position(17), Some(Position::new(2, 5)));
        assert_eq!(model.position(18), None);
    }

    #[test]
    fn input_and_output_ids_roundtrip() {
        let model = MODEL_293SV3;
        for logical in 0..TOTAL_CONTROLS {
            let output = model.output_id(logical).expect("in range");
            assert_eq!(
                model.logical_from_input(output),
                Some(logical),
                "roundtrip failed for logical {logical}"
            );
        }
    }

    #[test]
    fn physical_corners_match_hardware() {
        let model = MODEL_293SV3;
        assert_eq!(model.output_id(0), Some(13));
        assert_eq!(model.output_id(4), Some(1));
        assert_eq!(model.output_id(10), Some(15));
        assert_eq!(model.output_id(14), Some(3));
        assert_eq!(model.output_id(15), Some(16));
    }

    #[test]
    fn cells_cover_the_whole_panel_exactly_once() {
        let model = MODEL_293SV3;
        let cells: Vec<Cell> = model.cells().collect();
        assert_eq!(cells.len(), TOTAL_CONTROLS);
        for (index, cell) in cells.iter().enumerate() {
            assert_eq!(cell.logical, index);
            assert_eq!(Some(cell.output_id), model.output_id(index));
        }
        let mut ids: Vec<u8> = cells.iter().map(|cell| cell.output_id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), TOTAL_CONTROLS, "output ids must be unique");
    }

    #[test]
    fn side_cells_are_smaller_and_use_column_five() {
        let model = MODEL_293SV3;
        for logical in 0..TOTAL_CONTROLS {
            let cell = model.cell(logical).expect("in range");
            assert_eq!(cell.side, logical >= MAIN_KEY_COUNT);
            let expected = if cell.side {
                SIDE_CELL_SIZE
            } else {
                MAIN_KEY_SIZE
            };
            assert_eq!(cell.size, expected, "logical {logical}");
        }
        assert_eq!(
            model.image_size(15).map(|size| size.to_string()),
            Some("80x80".to_owned())
        );
        assert_eq!(
            model.image_size(0).map(|size| size.to_string()),
            Some("95x95".to_owned())
        );
    }

    #[test]
    fn unknown_ids_are_rejected() {
        let model = MODEL_293SV3;
        assert_eq!(model.logical_from_input(0), None);
        assert_eq!(model.logical_from_input(19), None);
        assert_eq!(model.logical_from_input(u8::MAX), None);
        assert_eq!(model.cell(TOTAL_CONTROLS), None);
        assert_eq!(model.output_id(TOTAL_CONTROLS), None);
        assert_eq!(model.logical(MAIN_ROWS, 0), None);
        assert_eq!(model.logical(0, MAIN_COLUMNS), None);
        assert_eq!(model.logical(2, 4), Some(14));
    }

    #[test]
    fn model_ids_map_to_the_293sv3() {
        assert_eq!(
            Model::from_ids(VENDOR_ID, PRODUCT_ID_293SV3),
            Some(MODEL_293SV3)
        );
        assert_eq!(Model::from_ids(VENDOR_ID, 0xFFFF), None);
        assert_eq!(Model::from_ids(0x1234, PRODUCT_ID_293SV3), None);
    }

    #[test]
    fn a_different_293_model_is_not_this_panel() {
        // 0x1005 is the StreamDock293V3: 800x480, 112x112 keys, 180 rotation.
        // Treating it as a 293SV3 would paint the wrong geometry.
        assert_eq!(Model::from_ids(VENDOR_ID, 0x1005), None);
    }
}
