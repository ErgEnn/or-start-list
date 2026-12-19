//! Info pages (docs/rewrite/research/06-ux.md §8): one tab per page in the
//! portal's order, the page's document under them.

use egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use egui::{ScrollArea, Stroke, Ui};

use crate::app::{App, Screen};
use crate::richtext::rich_text;
use crate::strings;
use crate::theme::{CHROME_SCALE, GAP, color};
use crate::widgets::{self, region};

impl App {
    pub(crate) fn info_screen(&mut self, ui: &mut Ui) {
        let screen = ui.max_rect();
        let (header, rest) = screen.split_top_bottom_at_y(screen.top() + 56.0);
        if widgets::page_header(ui, header, strings::INFO_PAGES, true) {
            self.screen = Screen::Main;
            return;
        }
        ui.painter().rect_filled(rest, 0, color::SURFACE);
        let pages = self.model.info_pages();
        // A page deleted in the portal while it was open: the last one that is left.
        let shown = self.info_page.min(pages.len().saturating_sub(1));
        let (tabs, body) = rest.split_top_bottom_at_y(rest.top() + 64.0);
        let mut chosen = shown;
        region(ui, "tabs", tabs, |ui| {
            ui.painter().hline(
                tabs.x_range(),
                tabs.bottom() - 0.5,
                Stroke::new(1.0, color::LINE),
            );
            ScrollArea::horizontal()
                .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                .scroll_source(ScrollSource::ALL)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(GAP);
                        for (index, page) in pages.iter().enumerate() {
                            let selected = index == shown;
                            if widgets::chip(ui, CHROME_SCALE, None, &page.title, selected)
                                .clicked()
                            {
                                chosen = index;
                            }
                        }
                        ui.add_space(GAP);
                    });
                });
        });
        if let Some(page) = pages.get(shown) {
            let s = self.text_scale();
            // Each page keeps its own place.
            widgets::page(ui, &page.id, body, 760.0, false, |ui| {
                rich_text(ui, &page.doc, s);
            });
        }
        self.info_page = chosen;
    }
}
