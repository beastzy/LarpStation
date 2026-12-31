//! The changelog and the version the installer will accept travel together.
use super::{label, Align, Context, Layout, Rect, DESIGN_WIDTH};
use crate::home::native::aligned_label;

const PER_PAGE: usize = 4;
const ROW: f64 = 114.;
const PAGER: f64 = 86.;

#[derive(Debug)]
pub(in crate::home) struct Review {
    pub(super) revision: String,
    summary: String,
    entries: Vec<String>,
    page: usize,
    pub(super) scroll: f64,
}

impl Review {
    pub(super) fn parse(data: &[u8]) -> Option<Self> {
        let response: serde_json::Value = serde_json::from_slice(data).ok()?;
        let revision = response["revision"].as_str()?;
        if !matches!(revision.len(), 40 | 64) || !revision.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let branch = response["branch"].as_str()?;
        let changes = response["changes"].as_array()?;
        if branch.is_empty() || !(1..=100).contains(&changes.len()) {
            return None;
        }
        let entries = changes
            .iter()
            .map(|value| {
                let line = value.as_str()?.trim();
                (!line.is_empty()).then(|| line.to_owned())
            })
            .collect::<Option<Vec<_>>>()?;
        let count = if response["truncated"].as_bool()? {
            format!("Latest {} changes", entries.len())
        } else if entries.len() == 1 {
            "1 change".to_owned()
        } else {
            format!("{} changes", entries.len())
        };
        let summary = format!("{branch}   ·   {}   ·   {count}", &revision[..8]);
        Some(Self {
            revision: revision.to_owned(),
            summary,
            entries,
            page: 0,
            scroll: 0.,
        })
    }

    fn pages(&self) -> usize {
        self.entries.len().div_ceil(PER_PAGE)
    }

    pub(super) fn turn(&mut self, forward: bool) -> bool {
        let before = self.page;
        self.page = if forward {
            (before + 1).min(self.pages() - 1)
        } else {
            before.saturating_sub(1)
        };
        before != self.page
    }

    // Reserve all rows on the last page so the action buttons stay still.
    pub(super) fn half_height(&self) -> f64 {
        let rows = self.entries.len().min(PER_PAGE) as f64;
        (270. + rows * ROW + if self.pages() > 1 { PAGER } else { 0. }) / 2.
    }

    pub(super) fn arrows(&self, layout: Layout) -> [(Rect, bool); 2] {
        let y = layout.height / 2. + layout.y(self.half_height() - 200.);
        let center = DESIGN_WIDTH / 2.;
        [
            (Rect(center - 216., y, 100., layout.y(80.)), self.page > 0),
            (
                Rect(center + 116., y, 100., layout.y(80.)),
                self.page + 1 < self.pages(),
            ),
        ]
    }

    pub(super) fn paint(&self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let center = DESIGN_WIDTH / 2.;
        let top = layout.height / 2. - layout.y(self.half_height());
        let width = 1370.;
        let left = center - width / 2.;
        let muted = (0.79, 0.82, 0.89);
        aligned_label(
            cr,
            &self.summary,
            (left, top + layout.y(97.)),
            width,
            layout.font(33.),
            1,
            Align::Center,
        );
        let list_top = top + layout.y(146.);
        let page = self.entries.iter().skip(self.page * PER_PAGE).take(PER_PAGE);
        for (index, entry) in page.enumerate() {
            let y = list_top + layout.y(ROW * index as f64);
            cr.set_source_rgba(1., 1., 1., 0.17);
            cr.rectangle(left, y, width, 1.5);
            cr.fill()?;
            let mid = y + layout.y(ROW / 2.);
            cr.set_source_rgb(muted.0, muted.1, muted.2);
            cr.arc(left + 15., mid, 5., 0., std::f64::consts::TAU);
            cr.fill()?;
            aligned_label(
                cr,
                entry,
                (left + 50., mid),
                width - 60.,
                layout.font(34.),
                2,
                Align::Left,
            );
        }
        if self.pages() > 1 {
            let arrows = self.arrows(layout);
            let Rect(_, pager_y, _, _) = arrows[0].0;
            let baseline = pager_y + layout.y(52.);
            label(
                cr,
                &format!("{} / {}", self.page + 1, self.pages()),
                (center, baseline),
                layout.font(32.),
                500,
                muted,
                Align::Center,
            );
            for ((Rect(x, _, w, _), enabled), icon) in arrows.into_iter().zip(["↑", "↓"]) {
                let color = if enabled { (1., 1., 1.) } else { (0.45, 0.47, 0.52) };
                label(
                    cr,
                    icon,
                    (x + w / 2., baseline),
                    layout.font(40.),
                    500,
                    color,
                    Align::Center,
                );
            }
        }
        Ok(())
    }
}
