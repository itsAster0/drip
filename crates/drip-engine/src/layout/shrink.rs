//! Shrinking a text down to `shrink_to` until it fits into its `lines` or its fixed height.
//! The engine asks `measure` for at most 6 smaller sizes (by halving the range) and keeps the answer by text, width, height limit and style.

use super::wire::{Mistake, Paragraph, Reader, Style, Wire};
use super::{Content, FAR, Id, Measure, REMEMBERED, Size, Tree, slot};
use std::collections::HashMap;

/// Scales font sizes, line heights, letter spacing and inline picture sizes of a paragraph by `ratio`.
pub(super) fn scaled_paragraph(paragraph: &Paragraph, ratio: f32) -> Paragraph {
    let mut out = paragraph.clone();
    out.style = scale_style(&out.style, ratio);
    for piece in &mut out.pieces {
        if let Some(picture) = &mut piece.picture {
            picture.width = (picture.width * ratio).clamp(0.01, 10_000.0);
            picture.height = (picture.height * ratio).clamp(0.01, 10_000.0);
        } else {
            piece.style = scale_style(&piece.style, ratio);
        }
    }
    out
}

fn scale_style(style: &Style, ratio: f32) -> Style {
    let mut out = style.clone();
    out.size = (out.size * ratio).clamp(0.01, 10_000.0);
    if out.line_height > 0.0 {
        out.line_height = (out.line_height * ratio).clamp(0.0, 100_000.0);
    }
    out.spacing = (out.spacing * ratio).clamp(-10_000.0, 10_000.0);
    out
}

pub(super) fn paragraph_base_size(paragraph: &Paragraph) -> f32 {
    paragraph
        .pieces
        .iter()
        .filter(|piece| piece.picture.is_none())
        .map(|piece| piece.style.size)
        .fold(paragraph.style.size, f32::max)
}

struct ShrinkJob {
    id: Id,
    width: i32,
    most_height: Option<i32>,
    lines: u16,
    least_ratio: f32,
    paragraph: Paragraph,
    key: Vec<u8>,
    low: f32,
    high: f32,
    best: (f32, [i32; 3]),
}

impl Tree {
    /// Returns the largest inner pixel height that `shrink_to` fits into, when a fixed height or `most_height` is set.
    pub(super) fn shrink_most_height(&self, n: usize) -> Option<i32> {
        let node = &self.nodes[n];
        if node.shrink_height > 0.0 {
            return Some(node.shrink_height.floor() as i32);
        }
        let pads: f64 = self.pads(n, 1).iter().sum();
        let bound = match node.values.size[1] {
            Size::Fixed(units) => Some(self.px(units)),
            _ if node.values.largest[1].is_finite() => Some(self.px(node.values.largest[1])),
            _ => None,
        }?;
        let (_, most) = self.limits(n, 1);
        let capped = bound.min(most);
        Some((capped - pads).max(0.0).floor() as i32)
    }

    /// Whether this node has a `shrink_to` that could make its letters smaller.
    pub(super) fn wants_shrink(&self, n: usize) -> bool {
        let node = &self.nodes[n];
        if node.shrink_to <= 0.0 {
            return false;
        }
        let Some(paragraph) =
            self.paint[n]
                .content
                .now
                .as_ref()
                .and_then(|content| match content {
                    Content::Text(paragraph)
                    | Content::Counting {
                        words: paragraph, ..
                    } => Some(paragraph),
                    _ => None,
                })
        else {
            return false;
        };
        let base = paragraph_base_size(paragraph);
        if base <= node.shrink_to {
            return false;
        }
        paragraph.lines > 0 || self.shrink_most_height(n).is_some()
    }

    /// Resolves all texts collected in `shrink_asks`, asking `measure` for at most 6 smaller sizes per node and keeping each answer.
    pub(super) fn resolve_shrinks(&mut self, measure: &mut dyn Measure) -> Result<(), Mistake> {
        if self.shrink_asks.is_empty() {
            return Ok(());
        }
        let asks = std::mem::take(&mut self.shrink_asks);
        let mut jobs = Vec::new();
        for (id, width) in asks {
            let n = slot(id);
            let Some(paragraph) = self.paint[n]
                .content
                .now
                .as_ref()
                .and_then(Content::measured)
            else {
                continue;
            };
            let most_height = self.shrink_most_height(n);
            let shrink_to = self.nodes[n].shrink_to;
            let base = paragraph_base_size(&paragraph);
            if shrink_to <= 0.0
                || base <= shrink_to
                || (paragraph.lines == 0 && most_height.is_none())
            {
                continue;
            }
            let least_ratio = (shrink_to / base).clamp(0.01 / base, 1.0);
            let key = shrink_cache_key(width, most_height, shrink_to, &paragraph);
            if let Some((ratio, size)) = self.remembered_shrunk(&key) {
                self.apply_shrunk(id, ratio, size);
                continue;
            }
            jobs.push(ShrinkJob {
                id,
                width,
                most_height,
                lines: paragraph.lines,
                least_ratio,
                paragraph,
                key,
                low: least_ratio,
                high: 1.0,
                best: (least_ratio, [0; 3]),
            });
        }
        if jobs.is_empty() {
            return Ok(());
        }

        // 1. Check whether the text already fits at ratio 1.0.
        let results = self.measure_shrink_step(measure, &jobs, |_| 1.0)?;
        let mut active = Vec::new();
        for (job, (fits, size)) in jobs.into_iter().zip(results) {
            if fits {
                self.apply_shrunk(job.id, 1.0, size);
                self.remember_shrunk(job.key, (1.0, size));
            } else {
                active.push(job);
            }
        }
        if active.is_empty() {
            return Ok(());
        }

        // 2. Try least_ratio (1st of at most 6 smaller sizes). If it still doesn't fit, stop at least_ratio.
        let results = self.measure_shrink_step(measure, &active, |job| job.least_ratio)?;
        let mut searching = Vec::new();
        for (mut job, (fits, size)) in active.into_iter().zip(results) {
            if !fits {
                self.apply_shrunk(job.id, job.least_ratio, size);
                self.remember_shrunk(job.key, (job.least_ratio, size));
            } else {
                job.best = (job.least_ratio, size);
                job.low = job.least_ratio;
                job.high = 1.0;
                searching.push(job);
            }
        }

        // 3. Halve the range up to 5 more times (at most 6 smaller sizes tried in all).
        for _ in 0..5 {
            if searching.is_empty() {
                break;
            }
            let results =
                self.measure_shrink_step(measure, &searching, |job| 0.5 * (job.low + job.high))?;
            for (job, (fits, size)) in searching.iter_mut().zip(results) {
                let middle = 0.5 * (job.low + job.high);
                if fits {
                    job.best = (middle, size);
                    job.low = middle;
                } else {
                    job.high = middle;
                }
            }
        }

        for job in searching {
            self.apply_shrunk(job.id, job.best.0, job.best.1);
            self.remember_shrunk(job.key, job.best);
        }
        Ok(())
    }

    fn apply_shrunk(&mut self, id: Id, ratio: f32, size: [i32; 3]) {
        let node = &mut self.nodes[slot(id)];
        node.shrunk = ratio;
        node.tall = size[1];
        node.base = size[2];
    }

    /// Evaluates one candidate ratio for every job in a single batched `measure` call.
    /// Returns `(fits, final_size)` per job.
    fn measure_shrink_step(
        &mut self,
        measure: &mut dyn Measure,
        jobs: &[ShrinkJob],
        ratio_of: impl Fn(&ShrinkJob) -> f32,
    ) -> Result<Vec<(bool, [i32; 3])>, Mistake> {
        let mut queries: Vec<(i32, Paragraph)> = Vec::with_capacity(jobs.len() * 2);
        let mut spans: Vec<(usize, Option<usize>)> = Vec::with_capacity(jobs.len());
        for job in jobs {
            let ratio = ratio_of(job);
            let mut unbounded = scaled_paragraph(&job.paragraph, ratio);
            unbounded.lines = 0;
            let open = queries.len();
            queries.push((job.width, unbounded));
            let capped = if job.lines > 0 {
                let mut limited = scaled_paragraph(&job.paragraph, ratio);
                limited.lines = job.lines;
                let at = queries.len();
                queries.push((job.width, limited));
                Some(at)
            } else {
                None
            };
            spans.push((open, capped));
        }

        let sizes = self.measure_batch(measure, &queries)?;
        let mut out = Vec::with_capacity(jobs.len());
        for (job, (open, capped)) in jobs.iter().zip(spans) {
            let open_size = sizes[open];
            let capped_size = capped.map_or(open_size, |at| sizes[at]);
            let fits_width = open_size[0] <= job.width;
            let fits_lines = capped.is_none() || open_size[1] <= capped_size[1];
            let fits_height = job.most_height.is_none_or(|most| open_size[1] <= most);
            let fits = fits_width && fits_lines && fits_height;
            out.push((fits, capped_size));
        }
        Ok(out)
    }

    /// Measures a batch of `(width, Paragraph)` pairs using the existing `answers` cache and at most one `measure.measure` call.
    fn measure_batch(
        &mut self,
        measure: &mut dyn Measure,
        queries: &[(i32, Paragraph)],
    ) -> Result<Vec<[i32; 3]>, Mistake> {
        let mut results = vec![[0i32; 3]; queries.len()];
        let mut block = Vec::new();
        let mut new: HashMap<Vec<u8>, usize> = HashMap::new();
        let mut waiting: Vec<(usize, usize)> = Vec::new();
        let mut question = std::mem::take(&mut self.room.question);

        for (at, (width, paragraph)) in queries.iter().enumerate() {
            question.clear();
            (*width).min(FAR).put(&mut question);
            paragraph.put(&mut question);
            if let Some(size) = self.remembered(&question) {
                results[at] = size;
            } else if let Some(&number) = new.get(&question) {
                waiting.push((at, number));
            } else {
                if block.is_empty() {
                    block.extend([0; 4]);
                }
                block.extend(&question);
                waiting.push((at, new.len()));
                new.insert(question.clone(), new.len());
            }
        }
        self.room.question = question;

        if new.is_empty() {
            return Ok(results);
        }
        block[..4].copy_from_slice(&(new.len() as u32).to_le_bytes());
        let bytes = measure.measure(&block);
        let r = &mut Reader::new(&bytes);
        let mut sizes = Vec::with_capacity(new.len());
        for _ in 0..new.len() {
            let at = r.at;
            let [width, height, base, lines] = <[i32; 4]>::get(r)?;
            if width < 0 || height < 0 || lines < 0 {
                return r.wrong(at, "a text without a size");
            }
            sizes.push([width, height, base]);
        }
        r.done()?;
        for (at, number) in waiting {
            results[at] = sizes[number];
        }
        for (asked, number) in new {
            self.remember(asked, sizes[number]);
        }
        Ok(results)
    }

    fn remembered_shrunk(&mut self, key: &[u8]) -> Option<(f32, [i32; 3])> {
        if let Some(&answer) = self.shrunk_answers.get(key) {
            return Some(answer);
        }
        let (key, answer) = self.older_shrunk_answers.remove_entry(key)?;
        self.remember_shrunk(key, answer);
        Some(answer)
    }

    fn remember_shrunk(&mut self, key: Vec<u8>, answer: (f32, [i32; 3])) {
        if self.shrunk_answers.len() >= REMEMBERED {
            self.older_shrunk_answers = std::mem::take(&mut self.shrunk_answers);
        }
        self.shrunk_answers.insert(key, answer);
    }
}

fn shrink_cache_key(
    width: i32,
    most_height: Option<i32>,
    shrink_to: f32,
    paragraph: &Paragraph,
) -> Vec<u8> {
    let mut key = Vec::with_capacity(64);
    width.min(FAR).put(&mut key);
    most_height.unwrap_or(-1).put(&mut key);
    shrink_to.to_bits().put(&mut key);
    paragraph.put(&mut key);
    key
}
