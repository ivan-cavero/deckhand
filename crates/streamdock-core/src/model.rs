use serde::{Deserialize, Serialize};

pub const VENDOR_ID: u16 = 0x6603;
pub const PRODUCT_ID_293SV3: u16 = 0x1014;
pub const PRODUCT_ID_293SV3_1005: u16 = 0x1005;

/// Vendor-defined HID usage page used by the Stream Dock family.
pub const USAGE_PAGE: u16 = 0xFFA0;
/// Usage id of the vendor-defined control interface.
pub const USAGE_ID: u16 = 1;

pub const MAIN_ROWS: usize = 3;
pub const MAIN_COLUMNS: usize = 5;
pub const MAIN_KEY_COUNT: usize = MAIN_ROWS * MAIN_COLUMNS;
pub const SIDE_CELL_COUNT: usize = 3;
pub const TOTAL_CONTROLS: usize = MAIN_KEY_COUNT + SIDE_CELL_COUNT;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub row: usize,
    pub column: usize,
}

impl Position {
    pub const fn new(row: usize, column: usize) -> Self {
        Self { row, column }
    }
}

/// A physical Stream Dock model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Model {
    /// Mirabox / HotSpot Stream Dock 293SV3.
    ///
    /// 15 main LCD keys in a 5x3 grid plus a status bar split into three
    /// 80x80 cells on the right-hand edge.
    StreamDock293Sv3,
}

pub const MODEL_293SV3: Model = Model::StreamDock293Sv3;

impl Model {
    pub fn from_ids(vendor_id: u16, product_id: u16) -> Option<Self> {
        match (vendor_id, product_id) {
            (VENDOR_ID, PRODUCT_ID_293SV3 | PRODUCT_ID_293SV3_1005) => Some(Self::StreamDock293Sv3),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::StreamDock293Sv3 => "Stream Dock 293SV3",
        }
    }

    pub fn rows(self) -> usize {
        MAIN_ROWS
    }

    pub fn columns(self) -> usize {
        MAIN_COLUMNS
    }

    pub fn main_key_count(self) -> usize {
        MAIN_KEY_COUNT
    }

    pub fn side_cell_count(self) -> usize {
        SIDE_CELL_COUNT
    }

    pub fn key_count(self) -> usize {
        TOTAL_CONTROLS
    }

    pub fn is_side(self, logical: usize) -> bool {
        (MAIN_KEY_COUNT..TOTAL_CONTROLS).contains(&logical)
    }

    /// Zero-based index 0..=2 when `logical` points at the right-hand status bar.
    pub fn side_index(self, logical: usize) -> Option<usize> {
        logical
            .checked_sub(MAIN_KEY_COUNT)
            .filter(|index| *index < SIDE_CELL_COUNT)
    }

    pub fn side_logical(self, index: usize) -> Option<usize> {
        (index < SIDE_CELL_COUNT).then_some(MAIN_KEY_COUNT + index)
    }

    /// Logical index is row-major over the main 5-column grid. The three side
    /// cells use logical indices 15, 16 and 17 and report column 5.
    pub fn position(self, logical: usize) -> Option<Position> {
        if logical < MAIN_KEY_COUNT {
            return Some(Position::new(logical / MAIN_COLUMNS, logical % MAIN_COLUMNS));
        }
        self.side_index(logical)
            .map(|index| Position::new(index, MAIN_COLUMNS))
    }

    /// Logical index for a main-grid cell. Side cells are addressed through
    /// [`Model::side_logical`].
    pub fn logical(self, row: usize, column: usize) -> Option<usize> {
        if row >= MAIN_ROWS || column >= MAIN_COLUMNS {
            return None;
        }
        Some(row * MAIN_COLUMNS + column)
    }

    /// Image size accepted by the device for a logical control.
    ///
    /// The three cells in the right-hand strip are 80x80; the 15 main keys are
    /// 95x95. The firmware expects the JPEG in the panel's native orientation,
    /// which [`crate::image_util::prepare_for_panel`] handles.
    pub fn image_size(self, logical: usize) -> (u32, u32) {
        if self.is_side(logical) {
            (80, 80)
        } else {
            (95, 95)
        }
    }

    /// Convert a logical position to the display id used by `BAT`/`CLE`.
    ///
    /// Main keys are wired in columns from right to left:
    /// input/output id 13 is the top-left key and id 3 is the bottom-right
    /// key. The status bar uses ids 16, 17 and 18 from top to bottom.
    pub fn output_id(self, logical: usize) -> Option<u8> {
        const OUTPUT_MAP: [u8; TOTAL_CONTROLS] = [
            13, 10, 7, 4, 1, // row 0
            14, 11, 8, 5, 2, // row 1
            15, 12, 9, 6, 3, // row 2
            16, 17, 18, // side cells, top to bottom
        ];
        OUTPUT_MAP.get(logical).copied()
    }

    /// Convert the id reported by the device into a logical position.
    pub fn logical_from_input(self, input_id: u8) -> Option<usize> {
        if input_id == 0 {
            return None;
        }
        const INPUT_MAP: [u8; TOTAL_CONTROLS] = [
            4, 9, 14, 3, 8, 13, 2, 7, 12, 1, 6, 11, 0, 5, 10, 15, 16, 17,
        ];
        INPUT_MAP
            .get((input_id - 1) as usize)
            .copied()
            .map(usize::from)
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
            let output = model.output_id(logical).unwrap();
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
}
