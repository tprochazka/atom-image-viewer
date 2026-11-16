use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(super) struct Group {
    pub start: u64,
    pub end: u64,
    // Never retain an unverified parent in the data passed to the UI.
    pub header: Option<PathBuf>,
}
#[derive(Debug)]
pub(super) struct GroupIndex {
    pub groups: Vec<Group>,
}
impl GroupIndex {
    pub fn build<'a>(
        paths: impl Iterator<Item = &'a PathBuf>,
        root: &Path,
        mut allowed: impl FnMut(&Path) -> bool,
        cancelled: impl Fn() -> bool,
    ) -> Option<Self> {
        let mut groups: Vec<Group> = Vec::new();
        let mut previous: Option<PathBuf> = None;
        for (index, path) in paths.enumerate() {
            if index % 128 == 0 && cancelled() {
                return None;
            }
            let parent = path.parent().unwrap_or(Path::new(""));
            if previous.as_deref() != Some(parent) {
                if cancelled() {
                    return None;
                }
                let header = (!(index == 0 && crate::settings::same_folder(parent, root))
                    && allowed(parent))
                .then(|| parent.to_path_buf());
                groups.push(Group {
                    start: index as u64,
                    end: index as u64,
                    header,
                });
                previous = Some(parent.to_path_buf());
            }
            groups.last_mut().unwrap().end = index as u64 + 1;
        }
        if cancelled() {
            None
        } else {
            Some(Self { groups })
        }
    }
}
#[derive(Debug)]
pub(super) struct GroupLayout {
    pub index: std::sync::Arc<GroupIndex>,
    pub columns: u64,
    rows: Vec<u64>,
    headers: Vec<u64>,
    pub total_rows: u64,
    pub total_headers: u64,
}
impl GroupLayout {
    pub fn new(index: std::sync::Arc<GroupIndex>, columns: u64) -> Self {
        let columns = columns.max(1);
        let (mut rows, mut headers) = (
            Vec::with_capacity(index.groups.len()),
            Vec::with_capacity(index.groups.len()),
        );
        let (mut r, mut h) = (0, 0);
        for group in &index.groups {
            rows.push(r);
            headers.push(h);
            r += (group.end - group.start).div_ceil(columns);
            h += u64::from(group.header.is_some());
        }
        Self {
            index,
            columns,
            rows,
            headers,
            total_rows: r,
            total_headers: h,
        }
    }
    pub fn height(&self, step: f32, header: f32) -> f32 {
        self.total_rows as f32 * step + self.total_headers as f32 * header
    }
    pub fn group_for_index(&self, index: u64) -> usize {
        self.index
            .groups
            .partition_point(|group| group.end <= index)
            .min(self.index.groups.len() - 1)
    }
    pub fn top(&self, group: usize, step: f32, header: f32) -> f32 {
        self.rows[group] as f32 * step + self.headers[group] as f32 * header
    }
    pub fn position(&self, index: u64, step: f32, header: f32) -> (u64, f32) {
        let n = self.group_for_index(index);
        let group = &self.index.groups[n];
        let relative = index.saturating_sub(group.start);
        (
            relative % self.columns,
            self.top(n, step, header)
                + (if group.header.is_some() { 1.0 } else { 0.0 }) * header
                + (relative / self.columns) as f32 * step,
        )
    }
    pub fn at_y(&self, y: f32, column: u64, step: f32, header: f32) -> u64 {
        let (mut low, mut high) = (0, self.index.groups.len());
        while low < high {
            let mid = (low + high) / 2;
            if self.top(mid, step, header) <= y {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let n = low.saturating_sub(1).min(self.index.groups.len() - 1);
        let group = &self.index.groups[n];
        let row = ((y
            - self.top(n, step, header)
            - (if group.header.is_some() { 1.0 } else { 0.0 }) * header)
            .max(0.0)
            / step.max(1.0))
        .floor() as u64;
        (group.start + row * self.columns + column.min(self.columns - 1)).min(group.end - 1)
    }
    pub fn move_rows(&self, index: u64, delta: i64) -> u64 {
        let n = self.group_for_index(index);
        let group = &self.index.groups[n];
        let relative = index.saturating_sub(group.start);
        let row = (self.rows[n] as i64 + (relative / self.columns) as i64 + delta)
            .clamp(0, self.total_rows.saturating_sub(1) as i64) as u64;
        let target = self
            .rows
            .partition_point(|start| *start <= row)
            .saturating_sub(1);
        let group = &self.index.groups[target];
        (group.start + (row - self.rows[target]) * self.columns + relative % self.columns)
            .min(group.end - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn groups_keep_partial_rows_and_header_gaps_in_both_orders() {
        let root = PathBuf::from("root");
        let paths: Vec<_> = [
            "root/a.jpg",
            "root/b.jpg",
            "root/sub/c.jpg",
            "root/sub/d.jpg",
            "root/sub/e.jpg",
            "root/third/f.jpg",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        for ordered in [paths.clone(), paths.iter().rev().cloned().collect()] {
            let index =
                Arc::new(GroupIndex::build(ordered.iter(), &root, |_| true, || false).unwrap());
            let layout = GroupLayout::new(index.clone(), 2);
            assert_eq!(index.groups.len(), 3);
            for i in 0..ordered.len() as u64 {
                let (column, top) = layout.position(i, 100.0, 30.0);
                assert_eq!(layout.at_y(top + 5.0, column, 100.0, 30.0), i);
            }
            for n in 1..index.groups.len() {
                let group = &index.groups[n];
                if group.header.is_some() {
                    assert_eq!(
                        layout.at_y(layout.top(n, 100.0, 30.0) + 5.0, 0, 100.0, 30.0),
                        group.start
                    );
                }
                assert_eq!(
                    layout.move_rows(group.start, -1),
                    index.groups[n - 1].end.saturating_sub(1).saturating_sub(
                        (index.groups[n - 1].end - index.groups[n - 1].start - 1) % 2
                    )
                );
            }
        }
    }
    #[test]
    fn denied_parent_is_not_retained_and_large_index_checks_only_groups() {
        let paths: Vec<_> = (0..100_000)
            .map(|n| PathBuf::from(format!("root/g{}/{}.jpg", n / 1000, n)))
            .collect();
        let mut checks = 0;
        let index = GroupIndex::build(
            paths.iter(),
            Path::new("root"),
            |parent| {
                checks += 1;
                !parent.ends_with("g50")
            },
            || false,
        )
        .unwrap();
        assert_eq!(checks, 100);
        assert_eq!(index.groups.len(), 100);
        assert!(index.groups[50].header.is_none());
        assert_eq!(index.groups[50].start, 50_000);
        assert!(
            GroupIndex::build(std::iter::empty(), Path::new("root"), |_| true, || false)
                .unwrap()
                .groups
                .is_empty()
        );
    }
    #[test]
    fn cancellation_stops_large_group_build() {
        let paths: Vec<_> = (0..4096)
            .map(|n| PathBuf::from(format!("root/g{n}/photo.jpg")))
            .collect();
        let checked = std::cell::Cell::new(0);
        let result = GroupIndex::build(
            paths.iter(),
            Path::new("root"),
            |_| {
                checked.set(checked.get() + 1);
                true
            },
            || checked.get() >= 7,
        );
        assert!(result.is_none());
        assert_eq!(checked.get(), 7);
    }
    #[test]
    fn filtered_positions_preserve_group_boundaries() {
        let all: Vec<_> = ["r/a/1.jpg", "r/a/2.jpg", "r/b/3.jpg", "r/c/4.jpg"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let positions = [1, 3];
        let index = GroupIndex::build(
            positions.into_iter().map(|i| &all[i]),
            Path::new("r"),
            |_| true,
            || false,
        )
        .unwrap();
        assert_eq!(
            index
                .groups
                .iter()
                .map(|g| (g.start, g.end))
                .collect::<Vec<_>>(),
            vec![(0, 1), (1, 2)]
        );
        let layout = GroupLayout::new(Arc::new(index), 3);
        assert_eq!(layout.position(1, 100.0, 30.0), (0, 160.0));
        assert_eq!(layout.move_rows(0, 1), 1);
    }
}
