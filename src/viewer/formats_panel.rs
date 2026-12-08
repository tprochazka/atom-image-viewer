use super::{Dialog, Viewer, photo_info_panel::info_row_galley};
use crate::{
    image_formats::{FormatRow, Source},
    localization::text as tr,
};
use eframe::egui;
use std::{
    cmp::Ordering,
    sync::{Arc, OnceLock},
};

pub(super) fn rows_id() -> egui::Id {
    egui::Id::unique("supported-format-rows")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Extension,
    Source,
    Write,
    Exif,
}

const COLUMNS: [Column; 5] = [
    Column::Name,
    Column::Extension,
    Column::Source,
    Column::Write,
    Column::Exif,
];
const SORT_MARKER_GAP: f32 = 6.0;
const SORT_MARKER_HALF_WIDTH: f32 = 3.0;
const SORT_MARKER_SPACE: f32 = SORT_MARKER_GAP + 2.0 * SORT_MARKER_HALF_WIDTH;

#[derive(Clone, Copy)]
struct Sort {
    column: Column,
    descending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: Column::Name,
            descending: false,
        }
    }
}

impl Sort {
    fn select(&mut self, column: Column) {
        self.descending = self.column == column && !self.descending;
        self.column = column;
    }

    fn compare(self, left: &FormatRow, right: &FormatRow) -> Ordering {
        let name = || natord::compare(&left.name.to_lowercase(), &right.name.to_lowercase());
        let order = match self.column {
            Column::Name => name(),
            Column::Extension => natord::compare(&left.extensions, &right.extensions),
            Column::Source => left.source.cmp(&right.source),
            Column::Write => left.writable.cmp(&right.writable),
            Column::Exif => left.exif.cmp(&right.exif),
        };
        let order = if self.descending {
            order.reverse()
        } else {
            order
        };
        order
            .then_with(name)
            .then_with(|| left.source.cmp(&right.source))
            .then_with(|| natord::compare(&left.extensions, &right.extensions))
    }
}

impl Viewer {
    pub(super) fn open_formats_panel(&mut self, ctx: &egui::Context) {
        let rows = Arc::new(OnceLock::<Vec<FormatRow>>::new());
        ctx.data_mut(|data| {
            data.insert_temp(rows_id(), rows.clone());
            data.remove_temp::<Sort>(rows_id().with("sort"));
        });
        self.dialog = Dialog::Formats;
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let _ = rows.set(crate::image_formats::rows());
            repaint.request_repaint();
        });
    }

    pub(super) fn formats_panel_body(&self, ui: &mut egui::Ui) {
        let rows = ui
            .ctx()
            .data(|data| data.get_temp::<Arc<OnceLock<Vec<FormatRow>>>>(rows_id()));
        let Some(rows) = rows.as_deref().and_then(OnceLock::get) else {
            ui.spinner();
            return;
        };
        let viewport_width = ui.available_width();
        ui.style_mut().always_scroll_the_only_direction = false;
        // Share horizontal scrolling between the header and body, and scroll
        // only the rows vertically so the sorting controls stay in view.
        egui::ScrollArea::horizontal()
            .id_salt("supported-formats-columns")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                formats_table(ui, rows, viewport_width);
            });
    }
}

fn formats_table(
    ui: &mut egui::Ui,
    rows: &[FormatRow],
    viewport_width: f32,
) -> egui::scroll_area::ScrollAreaOutput<()> {
    let scrollbar_width = ui.spacing().scroll.allocated_width();
    let viewport_width = (viewport_width - scrollbar_width).max(1.0);
    let mut padding = ui.spacing().item_spacing;
    let headers = [
        tr("name"),
        tr("format-extension"),
        tr("format-source"),
        tr("format-write"),
        "EXIF",
    ];
    let width_of = |text: &str| {
        info_row_galley(ui, egui::RichText::new(text).strong().into(), f32::INFINITY)
            .size()
            .x
    };
    let widths = headers.map(|label| width_of(label).ceil() + SORT_MARKER_SPACE);
    let yes_no_width = width_of(tr("format-yes")).max(width_of(tr("format-no")));
    let source_width = widths[2]
        .max(width_of(tr("format-built-in")))
        .max(width_of(tr("format-system")))
        .max(width_of(tr("format-plugin")));
    let write_width = widths[3].max(yes_no_width);
    let exif_width = widths[4].max(yes_no_width);
    let name_min = widths[0].max(width_of("JPEG"));
    let extension_min = widths[1].max(width_of(".jpeg"));
    let minimum = source_width + write_width + exif_width + name_min + extension_min;
    // Narrow windows can keep all column headings intact by using a smaller
    // horizontal gap before the table needs its horizontal scrollbar.
    padding.x = padding.x.min(((viewport_width - minimum) / 5.0).max(3.0));
    let fixed = source_width + write_width + exif_width + 5.0 * padding.x;
    let width = viewport_width.max(fixed + name_min + extension_min);
    let flexible = width - fixed - name_min - extension_min;
    let layout = [
        name_min + flexible * 0.43,
        extension_min + flexible * 0.57,
        source_width,
        write_width,
        exif_width,
    ];
    ui.set_width(width + scrollbar_width);
    ui.spacing_mut().item_spacing.y = 0.0;
    let order = format_header(ui, width, layout, padding, headers);
    ui.separator();
    let yes_no = |value| {
        if value {
            tr("format-yes")
        } else {
            tr("format-no")
        }
    };
    let mut sorted: Vec<_> = rows.iter().collect();
    sorted.sort_by(|left, right| order.compare(left, right));
    egui::ScrollArea::vertical()
        .id_salt("supported-formats-rows")
        .max_height(ui.available_height())
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (index, row) in sorted.into_iter().enumerate() {
                let source = match row.source {
                    Source::BuiltIn => tr("format-built-in"),
                    Source::System => tr("format-system"),
                    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
                    Source::Plugin => tr("format-plugin"),
                };
                format_row(
                    ui,
                    width,
                    layout,
                    padding,
                    index % 2 == 1,
                    [
                        row.name.as_str(),
                        row.extensions.as_str(),
                        source,
                        yes_no(row.writable),
                        yes_no(row.exif),
                    ]
                    .map(Into::into),
                );
            }
        })
}

fn format_header(
    ui: &mut egui::Ui,
    width: f32,
    columns: [f32; 5],
    padding: egui::Vec2,
    labels: [&str; 5],
) -> Sort {
    let sort_id = rows_id().with("sort");
    let mut sort = ui
        .ctx()
        .data(|data| data.get_temp::<Sort>(sort_id).unwrap_or_default());
    let galleys = std::array::from_fn::<_, 5, _>(|index| {
        info_row_galley(
            ui,
            egui::RichText::new(labels[index]).strong().into(),
            columns[index] - SORT_MARKER_SPACE,
        )
    });
    let text_height = galleys
        .iter()
        .map(|galley| galley.size().y)
        .fold(0.0, f32::max);
    let (row, _) = ui.allocate_exact_size(
        egui::vec2(width, text_height + padding.y),
        egui::Sense::hover(),
    );
    let mut left = row.left();
    let cell_rects = columns.map(|column| {
        let cell_width = column + padding.x;
        let rect = egui::Rect::from_min_size(
            egui::pos2(left, row.top()),
            egui::vec2(cell_width, row.height()),
        );
        left += cell_width;
        rect
    });
    let responses = std::array::from_fn::<_, 5, _>(|index| {
        let rect = cell_rects[index];
        let response = ui
            .interact(rect, sort_id.with(index), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), labels[index])
        });
        super::panels::panel_focus_item(ui, &response, false);
        if response.clicked() {
            sort.select(COLUMNS[index]);
            ui.ctx().data_mut(|data| data.insert_temp(sort_id, sort));
        }
        response
    });
    for (index, (response, galley)) in responses.into_iter().zip(galleys).enumerate() {
        let rect = response.rect;
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if response.hovered() {
            painter.rect_filled(
                rect.shrink(1.0),
                4.0,
                ui.visuals().widgets.hovered.weak_bg_fill,
            );
        }
        if response.has_focus() {
            for (thickness, color) in [(3.0, egui::Color32::BLACK), (1.5, egui::Color32::WHITE)] {
                painter.rect_stroke(
                    rect.shrink(1.0),
                    4.0,
                    egui::Stroke::new(thickness, color),
                    egui::StrokeKind::Inside,
                );
            }
        }
        let text_x = rect.left() + padding.x * 0.5;
        let text_y = row.center().y - galley.size().y * 0.5;
        let color = ui.visuals().text_color();
        if sort.column == COLUMNS[index] {
            let mid = text_x + galley.size().x + SORT_MARKER_GAP + SORT_MARKER_HALF_WIDTH;
            let marker_y = row.center().y;
            let shift = if sort.descending { 2.0 } else { -2.0 };
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(mid, marker_y + shift),
                    egui::pos2(mid - SORT_MARKER_HALF_WIDTH, marker_y - shift),
                    egui::pos2(mid + SORT_MARKER_HALF_WIDTH, marker_y - shift),
                ],
                color,
                egui::Stroke::NONE,
            ));
        }
        painter.galley(egui::pos2(text_x, text_y), galley, color);
    }
    sort
}

fn format_row(
    ui: &mut egui::Ui,
    width: f32,
    columns: [f32; 5],
    padding: egui::Vec2,
    striped: bool,
    cells: [egui::WidgetText; 5],
) {
    let galleys = std::array::from_fn::<_, 5, _>(|index| {
        info_row_galley(ui, cells[index].clone(), columns[index])
    });
    let height = galleys
        .iter()
        .map(|galley| galley.size().y)
        .fold(0.0, f32::max)
        + padding.y;
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    if striped {
        ui.painter()
            .rect_filled(row, 0.0, ui.visuals().faint_bg_color);
    }
    let mut left = row.left() + padding.x * 0.5;
    for (column, galley) in columns.into_iter().zip(galleys) {
        let rect = egui::Rect::from_min_size(
            egui::pos2(left, row.center().y - galley.size().y * 0.5),
            egui::vec2(column, galley.size().y),
        );
        let mut cell = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        cell.set_clip_rect(cell.clip_rect().intersect(rect));
        cell.add(egui::Label::new(galley));
        left += column + padding.x;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_wheel_scroll_leaves_the_formats_header_in_place() {
        let ctx = egui::Context::default();
        let rows: Vec<_> = (0..60)
            .map(|index| FormatRow {
                name: format!("Format {index}"),
                extensions: ".test".into(),
                source: Source::BuiltIn,
                writable: true,
                exif: false,
            })
            .collect();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 260.0));
        let name_header_id = rows_id().with("sort").with(0_usize);
        let frame = |events| {
            let mut body_offset = 0.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let width = ui.available_width();
                    body_offset = egui::ScrollArea::horizontal()
                        .auto_shrink([false, false])
                        .show(ui, |ui| formats_table(ui, &rows, width))
                        .inner
                        .state
                        .clamped_offset()
                        .y;
                },
            );
            output.textures_delta.clear();
            (ctx.read_response(name_header_id).unwrap().rect, body_offset)
        };
        let (header, initial_offset) = frame(Vec::new());
        assert_eq!(initial_offset, 0.0);
        let (scrolled_header, offset) = frame(vec![
            egui::Event::PointerMoved(bounds.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -180.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
            },
        ]);
        assert_eq!(scrolled_header, header);
        assert!(offset > initial_offset);
    }

    #[test]
    fn sorts_each_column_and_reverses_the_current_header() {
        let jpeg = FormatRow {
            name: "JPEG".into(),
            extensions: ".jpg".into(),
            source: Source::BuiltIn,
            writable: true,
            exif: true,
        };
        let bmp = FormatRow {
            name: "BMP".into(),
            extensions: ".bmp".into(),
            source: Source::System,
            writable: false,
            exif: false,
        };
        let mut sort = Sort::default();
        assert_eq!(sort.compare(&bmp, &jpeg), Ordering::Less);
        for (column, expected) in [
            (Column::Extension, Ordering::Less),
            (Column::Source, Ordering::Greater),
            (Column::Write, Ordering::Less),
            (Column::Exif, Ordering::Less),
            (Column::Name, Ordering::Less),
        ] {
            sort.select(column);
            assert_eq!(sort.compare(&bmp, &jpeg), expected);
            sort.select(column);
            assert_eq!(sort.compare(&bmp, &jpeg), expected.reverse());
        }
        let system_jpeg = FormatRow {
            source: Source::System,
            ..jpeg
        };
        let builtin_jpeg = FormatRow {
            name: "JPEG".into(),
            extensions: ".jpg".into(),
            source: Source::BuiltIn,
            writable: true,
            exif: true,
        };
        assert_eq!(
            Sort::default().compare(&builtin_jpeg, &system_jpeg),
            Ordering::Less
        );
    }
}
