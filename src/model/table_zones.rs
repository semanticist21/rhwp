//! 셀 영역(cellzone)이 차지하는 자리.
//!
//! 끝 주소는 격자 자리가 아니라 영역의 끝을 덮는 실제 셀의 주소다(#6619). 한글 2024는 끝 주소에
//! 셀이 없는 영역을 열 때 말없이 버린다. 그래서 편집은 영역을 격자 경계로 옮긴 뒤 끝을 덮는 셀의
//! 주소로 되돌려 적는다. 합치기·나누기·줄·칸 편집에서 영역이 옮는 자리는 한글 2024 실측과 같다.
use super::{Cell, Table, TableZone};

/// 영역이 덮는 [시작 행, 시작 열, 끝 행, 끝 열). 끝은 다음 행·열이다.
pub(crate) type ZoneArea = [u16; 4];

impl Table {
    /// 영역이 덮는 자리. 끝 주소를 덮는 셀이 병합돼 있으면 그 셀 끝까지다.
    pub(crate) fn zone_area(&self, zone: &TableZone) -> ZoneArea {
        let (row, col) = (zone.end_row, zone.end_col);
        let (bottom, right) = self.cell_covering(row, col).map_or(
            (row.saturating_add(1), col.saturating_add(1)),
            |cell| {
                (
                    cell.row.saturating_add(cell.row_span),
                    cell.col.saturating_add(cell.col_span),
                )
            },
        );
        [zone.start_row, zone.start_col, bottom, right]
    }

    /// 격자를 바꾸기 전에 재어 `place_zones`로 옮길 자리들(`zones`와 같은 순서).
    pub(crate) fn zone_areas(&self) -> Vec<ZoneArea> {
        self.zones.iter().map(|zone| self.zone_area(zone)).collect()
    }

    /// 자리 `area`를 덮는 영역. 끝은 그 끝을 덮는 셀의 주소로 적고, 빈 자리나 표 밖이면 없다.
    pub(crate) fn zone_over(&self, area: ZoneArea, border_fill_id: u16) -> Option<TableZone> {
        let [top, left, bottom, right] = area;
        let (bottom, right) = (bottom.min(self.row_count), right.min(self.col_count));
        if top >= bottom || left >= right {
            return None;
        }
        let (end_row, end_col) = self
            .cell_covering(bottom - 1, right - 1)
            .map_or((bottom - 1, right - 1), |cell| (cell.row, cell.col));
        Some(TableZone {
            start_row: top.min(end_row),
            start_col: left.min(end_col),
            end_row,
            end_col,
            border_fill_id,
        })
    }

    /// 격자를 바꾼 뒤 영역을 `areas`(`zones`와 같은 순서) 자리에 다시 놓는다. 남은 자리가 없는 영역은 없앤다.
    pub(crate) fn place_zones(&mut self, areas: impl IntoIterator<Item = ZoneArea>) {
        self.zones = areas
            .into_iter()
            .zip(&self.zones)
            .filter_map(|(area, zone)| self.zone_over(area, zone.border_fill_id))
            .collect();
    }

    /// 영역마다 (덮는 자리, 테두리/배경 ID). 셀을 고치며 돌 때 미리 재어 둔다.
    pub(crate) fn zone_fill_areas(&self) -> Vec<(ZoneArea, u16)> {
        (self.zones.iter())
            .map(|zone| (self.zone_area(zone), zone.border_fill_id))
            .collect()
    }

    /// 셀이 영역 안에서 시작하는가.
    pub(crate) fn zone_covers(&self, zone: &TableZone, cell: &Cell) -> bool {
        let [top, left, bottom, right] = self.zone_area(zone);
        (top..bottom).contains(&cell.row) && (left..right).contains(&cell.col)
    }

    /// 모든 영역이 표 안에 있고 끝 주소가 실제 셀인가.
    pub(crate) fn zones_end_at_cells(&self) -> bool {
        self.zones.iter().all(|zone| {
            self.zone_over(self.zone_area(zone), zone.border_fill_id)
                .is_some_and(|z| {
                    (z.start_row, z.start_col, z.end_row, z.end_col)
                        == (zone.start_row, zone.start_col, zone.end_row, zone.end_col)
                })
        })
    }

    fn cell_covering(&self, row: u16, col: u16) -> Option<&Cell> {
        let covers = |cell: &&Cell| {
            (cell.row..cell.row.saturating_add(cell.row_span)).contains(&row)
                && (cell.col..cell.col.saturating_add(cell.col_span)).contains(&col)
        };
        // 셀마다 부르는 곳이 있어 격자 색인부터 본다. 셀을 옮긴 뒤 색인을 다시 만들기 전이면 셀을 훑는다.
        (self.cell_at(row, col).filter(covers)).or_else(|| self.cells.iter().find(covers))
    }
}
