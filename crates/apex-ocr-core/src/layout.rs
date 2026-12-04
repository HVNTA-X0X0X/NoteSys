use crate::types::{
    BBox, BlockKind, DocumentBlock, EscalationCandidate, EscalationReason, OcrPage, Quad, TextLine,
};
use image::GrayImage;

/// Reconstruct semantic blocks, reading order, tables, lists, headings, and escalation candidates.
/// Operates directly on `gray` (inline Otsu threshold) without allocating a full-page binary mask.
pub fn reconstruct_page_layout(
    lines: Vec<TextLine>,
    gray: &GrayImage,
    escalation_conf_thresh: f32,
) -> (Vec<DocumentBlock>, Vec<EscalationCandidate>) {
    if lines.is_empty() {
        return (Vec::new(), Vec::new());
    }

    // 1. Merge horizontally fragmented OCR detections sharing the same text baseline.
    let merged_lines = merge_horizontal_fragments(lines);

    // Compute page median line height for layout scale invariance.
    let median_h = compute_median_line_height(&merged_lines);

    // 2. Recover reading order via recursive XY-Cut (handles multi-column documents cleanly).
    let ordered = xy_cut_order(&merged_lines, median_h, 0);

    // 3. Detect ruled table grids directly from grayscale & match lines into table cells.
    let ruled_grids = detect_ruled_tables(gray);

    let mut consumed = vec![false; ordered.len()];
    let mut blocks: Vec<(usize, DocumentBlock)> = Vec::new();

    for grid in ruled_grids {
        let mut cell_texts = vec![vec![String::new(); grid.cols.len() - 1]; grid.rows.len() - 1];
        let mut grid_lines = Vec::new();
        let mut grid_indices = Vec::new();

        for (idx, line) in ordered.iter().enumerate() {
            if consumed[idx] {
                continue;
            }
            let cx = line.bbox.center_x();
            let cy = line.bbox.center_y();
            if cx >= grid.bbox.x
                && cx <= grid.bbox.right()
                && cy >= grid.bbox.y
                && cy <= grid.bbox.bottom()
                && let (Some(r), Some(c)) = (find_bin(&grid.rows, cy), find_bin(&grid.cols, cx)) {
                    let cell = &mut cell_texts[r][c];
                    if !cell.is_empty() {
                        cell.push(' ');
                    }
                    cell.push_str(line.text.trim());
                    grid_lines.push(line.clone());
                    grid_indices.push(idx);
                }
        }

        if grid_lines.len() >= 2 {
            let first_rank = *grid_indices.first().unwrap_or(&0);
            for idx in grid_indices {
                consumed[idx] = true;
            }
            let conf = avg_confidence(&grid_lines);
            let md = format_table_text(&cell_texts);
            let needs_esc = conf < escalation_conf_thresh;
            blocks.push((
                first_rank,
                DocumentBlock {
                    kind: BlockKind::Table { rows: cell_texts },
                    bbox: grid.bbox,
                    text: md,
                    confidence: conf,
                    lines: grid_lines,
                    needs_escalation: needs_esc,
                },
            ));
        }
    }

    // 4. Group remaining lines into contiguous vertical sections respecting XY-cut order.
    let remaining_with_rank: Vec<(usize, TextLine)> = ordered
        .into_iter()
        .enumerate()
        .filter_map(|(i, l)| if !consumed[i] { Some((i, l)) } else { None })
        .collect();
    let remaining: Vec<TextLine> = remaining_with_rank.iter().map(|(_, l)| l.clone()).collect();

    // 5. Within remaining lines, detect borderless aligned tables first, then paragraphs/headings/lists/formulas.
    let remaining_blocks = group_and_classify_lines(remaining, median_h, escalation_conf_thresh);
    let mut rem_cursor = 0usize;
    for blk in remaining_blocks {
        let count = blk.lines.len().max(1);
        let rank = remaining_with_rank
            .get(rem_cursor)
            .map(|(r, _)| *r)
            .unwrap_or(usize::MAX);
        rem_cursor += count;
        blocks.push((rank, blk));
    }

    // Preserve exact XY-cut reading order across ruled tables and remaining blocks.
    blocks.sort_by_key(|(rank, _)| *rank);

    let mut final_blocks = Vec::with_capacity(blocks.len());
    let mut candidates = Vec::new();

    for (blk_idx, (_, mut blk)) in blocks.into_iter().enumerate() {
        if let Some((reason, conf)) = classify_escalation(&blk, escalation_conf_thresh) {
            blk.needs_escalation = true;
            candidates.push(EscalationCandidate {
                block_index: blk_idx,
                bbox: blk.bbox,
                reason,
                confidence: conf,
                hint_text: blk.text.clone(),
            });
        }
        final_blocks.push(blk);
    }

    (final_blocks, candidates)
}

/// Merge fragments that belong to the same physical line (high vertical overlap & small horizontal gap).
fn merge_horizontal_fragments(mut lines: Vec<TextLine>) -> Vec<TextLine> {
    if lines.len() <= 1 {
        return lines;
    }
    lines.sort_by(|a, b| {
        let dy = a.bbox.center_y() - b.bbox.center_y();
        if dy.abs() < (a.bbox.height.min(b.bbox.height) * 0.45) {
            a.bbox.x.total_cmp(&b.bbox.x)
        } else {
            a.bbox.center_y().total_cmp(&b.bbox.center_y())
        }
    });

    let mut merged: Vec<TextLine> = Vec::with_capacity(lines.len());
    for line in lines {
        let mut did_merge = false;
        if let Some(prev) = merged.last_mut() {
            let min_h = prev.bbox.height.min(line.bbox.height).max(4.0);
            let y_overlap = (prev.bbox.bottom().min(line.bbox.bottom())
                - prev.bbox.y.max(line.bbox.y))
            .max(0.0);
            let same_row = y_overlap >= min_h * 0.55
                || (prev.bbox.center_y() - line.bbox.center_y()).abs() <= min_h * 0.35;
            let gap = line.bbox.x - prev.bbox.right();
            // Merge only tight intra-line word/token fragments; keep wide column gaps (> 2.2 * line_h) separate!
            if same_row && gap >= -min_h * 0.4 && gap <= min_h * 2.2 {
                if gap > min_h * 0.12 && !prev.text.ends_with(' ') && !line.text.starts_with(' ') {
                    prev.text.push(' ');
                }
                prev.text.push_str(line.text.trim());
                prev.confidence = (prev.confidence + line.confidence) * 0.5;
                prev.bbox = prev.bbox.union(&line.bbox);
                prev.quad = Quad::from_bbox(prev.bbox);
                did_merge = true;
            }
        }
        if !did_merge {
            merged.push(line);
        }
    }
    merged
}

fn compute_median_line_height(lines: &[TextLine]) -> f32 {
    let mut hs: Vec<f32> = lines
        .iter()
        .map(|l| l.bbox.height)
        .filter(|&h| h > 2.0)
        .collect();
    if hs.is_empty() {
        return 20.0;
    }
    hs.sort_by(|a, b| a.total_cmp(b));
    hs[hs.len() / 2]
}

enum XSplit {
    Columns(Vec<TextLine>, Vec<TextLine>),
    TableKeepIntact,
    None,
}

/// Recursive XY-Cut reading-order recovery for single- and multi-column layouts.
pub fn xy_cut_order(lines: &[TextLine], median_h: f32, depth: usize) -> Vec<TextLine> {
    if lines.len() <= 1 || depth > 12 {
        return lines.to_vec();
    }

    let mut bounds = lines[0].bbox;
    for l in &lines[1..] {
        bounds = bounds.union(&l.bbox);
    }

    // 1. Try splitting horizontally by wide vertical whitespace valleys (column gutters),
    //    unless the aligned rows form a borderless table of short cells.
    let min_col_gap = (median_h * 1.6).max(20.0);
    let mut skip_y_split = false;
    match split_along_x_gutter(lines, bounds, min_col_gap, median_h) {
        XSplit::Columns(left, right) => {
            let mut out = xy_cut_order(&left, median_h, depth + 1);
            out.extend(xy_cut_order(&right, median_h, depth + 1));
            return out;
        }
        XSplit::TableKeepIntact => {
            skip_y_split = true;
        }
        XSplit::None => {}
    }

    // 2. Try splitting vertically by horizontal whitespace gaps.
    if !skip_y_split {
        let min_row_gap = (median_h * 0.7).max(8.0);
        if let Some((top, bottom)) = split_along_y_gutter(lines, bounds, min_row_gap) {
            let mut out = xy_cut_order(&top, median_h, depth + 1);
            out.extend(xy_cut_order(&bottom, median_h, depth + 1));
            return out;
        }
    }

    let mut leaf = lines.to_vec();
    leaf.sort_by(|a, b| {
        let dy = a.bbox.y - b.bbox.y;
        if dy.abs() < median_h * 0.45 {
            a.bbox.x.total_cmp(&b.bbox.x)
        } else {
            a.bbox.y.total_cmp(&b.bbox.y)
        }
    });
    leaf
}

fn split_along_x_gutter(
    lines: &[TextLine],
    bounds: BBox,
    min_gap: f32,
    median_h: f32,
) -> XSplit {
    let mut x_intervals: Vec<(f32, f32)> = lines
        .iter()
        .map(|l| (l.bbox.x, l.bbox.right()))
        .collect();
    x_intervals.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut cur_end = x_intervals[0].1;
    let mut best_split_x: Option<f32> = None;
    let mut best_gap = min_gap;

    for &(start, end) in &x_intervals[1..] {
        let gap = start - cur_end;
        if gap > best_gap && cur_end > bounds.x + 4.0 && start < bounds.right() - 4.0 {
            best_gap = gap;
            best_split_x = Some((cur_end + start) * 0.5);
        }
        cur_end = cur_end.max(end);
    }

    let Some(split_x) = best_split_x else {
        return XSplit::None;
    };
    let mut left = Vec::new();
    let mut right = Vec::new();
    for l in lines {
        if l.bbox.center_x() <= split_x {
            left.push(l.clone());
        } else {
            right.push(l.clone());
        }
    }
    if left.is_empty() || right.is_empty() {
        return XSplit::None;
    }

    // Do not split a borderless table into separate columns: if left and right have
    // aligned short cells on >= 3 shared rows, keep them together for table parsing.
    if looks_like_aligned_table_split(&left, &right, median_h) {
        return XSplit::TableKeepIntact;
    }

    XSplit::Columns(left, right)
}

fn looks_like_aligned_table_split(left: &[TextLine], right: &[TextLine], median_h: f32) -> bool {
    if left.len() < 3 || right.len() < 3 {
        return false;
    }
    let aligned_pairs = left
        .iter()
        .filter(|l| {
            right
                .iter()
                .any(|r| (l.bbox.center_y() - r.bbox.center_y()).abs() <= median_h * 0.45)
        })
        .count();
    let total_rows = left.len().max(right.len());
    if aligned_pairs * 5 < total_rows * 4 {
        return false;
    }
    let total_cells = left.len() + right.len();
    let total_words: usize = left
        .iter()
        .chain(right.iter())
        .map(|l| l.text.split_whitespace().count())
        .sum();
    let avg_words = total_words as f32 / total_cells as f32;

    let mut widths: Vec<f32> = left
        .iter()
        .chain(right.iter())
        .map(|l| l.bbox.width)
        .collect();
    widths.sort_by(|a, b| a.total_cmp(b));
    let median_cell_w = widths[widths.len() / 2];

    avg_words <= 3.0 && median_cell_w <= median_h * 8.0
}

fn split_along_y_gutter(
    lines: &[TextLine],
    bounds: BBox,
    min_gap: f32,
) -> Option<(Vec<TextLine>, Vec<TextLine>)> {
    let mut y_intervals: Vec<(f32, f32)> = lines
        .iter()
        .map(|l| (l.bbox.y, l.bbox.bottom()))
        .collect();
    y_intervals.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut cur_end = y_intervals[0].1;
    let mut best_split_y: Option<f32> = None;
    let mut best_gap = min_gap;

    for &(start, end) in &y_intervals[1..] {
        let gap = start - cur_end;
        if gap > best_gap && cur_end > bounds.y + 2.0 && start < bounds.bottom() - 2.0 {
            best_gap = gap;
            best_split_y = Some((cur_end + start) * 0.5);
        }
        cur_end = cur_end.max(end);
    }

    let split_y = best_split_y?;
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for l in lines {
        if l.bbox.center_y() <= split_y {
            top.push(l.clone());
        } else {
            bottom.push(l.clone());
        }
    }
    if top.is_empty() || bottom.is_empty() {
        None
    } else {
        Some((top, bottom))
    }
}

struct RuledGrid {
    bbox: BBox,
    rows: Vec<f32>,
    cols: Vec<f32>,
}

/// Detect ruled tables by locating continuous dark horizontal and vertical grid runs in `gray`
/// using an inline Otsu threshold (zero extra image allocation).
fn detect_ruled_tables(gray: &GrayImage) -> Vec<RuledGrid> {
    let (w, h) = gray.dimensions();
    if w < 60 || h < 60 {
        return Vec::new();
    }
    let wu = w as usize;
    let hu = h as usize;
    let raw = gray.as_raw();
    let (mut min_p, mut max_p) = (255u8, 0u8);
    for &p in raw.iter().step_by((raw.len() / 4096).max(1)) {
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    if max_p.saturating_sub(min_p) < 16 {
        return Vec::new();
    }
    let thresh = crate::preprocess::otsu_threshold(gray).max(64);

    // Find rows with long continuous horizontal ink segments (>= 20% of width or >= 80px).
    let min_h_run = (wu / 5).max(80).min(wu);
    let mut h_segments: Vec<(usize, usize, usize)> = Vec::new(); // (y, x_start, x_end)
    for y in 0..hu {
        let row = &raw[y * wu..(y + 1) * wu];
        let mut run_start: Option<usize> = None;
        for (x, &p) in row.iter().enumerate() {
            if p < thresh {
                if run_start.is_none() {
                    run_start = Some(x);
                }
            } else if let Some(s) = run_start.take()
                && x - s >= min_h_run {
                    h_segments.push((y, s, x));
                }
        }
        if let Some(s) = run_start
            && wu - s >= min_h_run {
                h_segments.push((y, s, wu));
            }
    }
    if h_segments.len() < 2 {
        return Vec::new();
    }

    // Find columns with long continuous vertical ink segments (>= 40px).
    let min_v_run = (hu / 10).max(40).min(hu);
    let mut v_segments: Vec<(usize, usize, usize)> = Vec::new(); // (x, y_start, y_end)
    for x in 0..wu {
        let mut run_start: Option<usize> = None;
        for y in 0..hu {
            let p = raw[y * wu + x];
            if p < thresh {
                if run_start.is_none() {
                    run_start = Some(y);
                }
            } else if let Some(s) = run_start.take()
                && y - s >= min_v_run {
                    v_segments.push((x, s, y));
                }
        }
        if let Some(s) = run_start
            && hu - s >= min_v_run {
                v_segments.push((x, s, hu));
            }
    }
    if v_segments.len() < 2 {
        return Vec::new();
    }

    // Cluster horizontal line positions and vertical line positions that intersect each other.
    let h_lines = cluster_1d(
        &h_segments.iter().map(|&(y, _, _)| y as f32).collect::<Vec<_>>(),
        4.0,
    );
    let v_lines = cluster_1d(
        &v_segments.iter().map(|&(x, _, _)| x as f32).collect::<Vec<_>>(),
        4.0,
    );
    if h_lines.len() < 3 || v_lines.len() < 3 {
        return Vec::new();
    }

    // Verify intersections at boundary corners (at least 45% of expected grid crossings are inked).
    let mut hits = 0usize;
    let total_crossings = h_lines.len() * v_lines.len();
    for &hy in &h_lines {
        for &vx in &v_lines {
            let yi = (hy.round() as isize).clamp(0, (hu as isize - 1).max(0)) as usize;
            let xi = (vx.round() as isize).clamp(0, (wu as isize - 1).max(0)) as usize;
            let mut found = false;
            for dy in -2isize..=2 {
                for dx in -2isize..=2 {
                    let yy = (yi as isize + dy).clamp(0, (hu as isize - 1).max(0)) as usize;
                    let xx = (xi as isize + dx).clamp(0, (wu as isize - 1).max(0)) as usize;
                    if raw[yy * wu + xx] < thresh {
                        found = true;
                        break;
                    }
                }
                if found {
                    break;
                }
            }
            if found {
                hits += 1;
            }
        }
    }

    if (hits as f32 / total_crossings as f32) < 0.45 {
        return Vec::new();
    }

    let (Some(&x1), Some(&x2), Some(&y1), Some(&y2)) = (
        v_lines.first(),
        v_lines.last(),
        h_lines.first(),
        h_lines.last(),
    ) else {
        return Vec::new();
    };
    vec![RuledGrid {
        bbox: BBox::from_xyxy(x1, y1, x2, y2),
        rows: h_lines,
        cols: v_lines,
    }]
}

fn cluster_1d(vals: &[f32], tol: f32) -> Vec<f32> {
    if vals.is_empty() {
        return Vec::new();
    }
    let mut sorted = vals.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mut clusters: Vec<(f32, usize)> = Vec::new();
    for v in sorted {
        if let Some((mean, cnt)) = clusters.last_mut()
            && (v - *mean).abs() <= tol {
                *mean = (*mean * (*cnt as f32) + v) / (*cnt as f32 + 1.0);
                *cnt += 1;
                continue;
            }
        clusters.push((v, 1));
    }
    clusters.into_iter().map(|(m, _)| m).collect()
}

fn find_bin(edges: &[f32], val: f32) -> Option<usize> {
    if edges.len() < 2 {
        return None;
    }
    (0..(edges.len() - 1)).find(|&i| val >= edges[i] - 3.0 && val <= edges[i + 1] + 3.0)
}

fn group_and_classify_lines(
    lines: Vec<TextLine>,
    median_h: f32,
    escalation_conf_thresh: f32,
) -> Vec<DocumentBlock> {
    if lines.is_empty() {
        return Vec::new();
    }

    // Group lines by visual rows first so borderless aligned tables can be spotted.
    let rows = cluster_lines_into_rows(&lines, median_h);
    let mut blocks = Vec::new();
    let mut i = 0usize;

    while i < rows.len() {
        // Check for >= 3 consecutive multi-cell rows forming a borderless table.
        if let Some((end_idx, table_rows, table_bbox, table_lines)) =
            try_parse_borderless_table(&rows, i, median_h)
        {
            let conf = avg_confidence(&table_lines);
            let md = format_table_text(&table_rows);
            blocks.push(DocumentBlock {
                kind: BlockKind::Table { rows: table_rows },
                bbox: table_bbox,
                text: md,
                confidence: conf,
                lines: table_lines,
                needs_escalation: conf < escalation_conf_thresh,
            });
            i = end_idx;
            continue;
        }

        // Otherwise process single-row lines in reading order.
        let mut row_lines = rows[i].clone();
        row_lines.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));

        // Check if this single row is a heading, list item, formula, or start of a paragraph.
        if row_lines.len() == 1 {
            if let Some(level) = classify_heading_level(&row_lines[0], median_h) {
                let bbox = row_lines[0].bbox;
                let text = row_lines[0].text.clone();
                let conf = row_lines[0].confidence;
                blocks.push(DocumentBlock {
                    kind: BlockKind::Heading { level },
                    bbox,
                    text,
                    confidence: conf,
                    lines: row_lines,
                    needs_escalation: conf < escalation_conf_thresh,
                });
                i += 1;
                continue;
            }
            if let Some((ordered, indent)) =
                classify_list_item(&row_lines[0].text, row_lines[0].bbox.x, &lines, median_h)
            {
                // Collect wrapped continuation lines belonging to this list item.
                let mut item_lines = row_lines;
                let mut j = i + 1;
                while j < rows.len() && rows[j].len() == 1 {
                    let next = &rows[j][0];
                    let v_gap = next.bbox.y - item_lines.last().map_or(next.bbox.y, |l| l.bbox.bottom());
                    if v_gap > median_h * 0.85
                        || classify_heading_level(next, median_h).is_some()
                        || classify_list_item(&next.text, next.bbox.x, &lines, median_h).is_some()
                        || (next.bbox.x - item_lines[0].bbox.x).abs() > median_h * 3.0
                    {
                        break;
                    }
                    item_lines.push(next.clone());
                    j += 1;
                }
                let bbox = union_lines(&item_lines);
                let conf = avg_confidence(&item_lines);
                let text = item_lines
                    .iter()
                    .map(|l| l.text.trim())
                    .collect::<Vec<_>>()
                    .join(" ");
                blocks.push(DocumentBlock {
                    kind: BlockKind::ListItem { ordered, indent },
                    bbox,
                    text,
                    confidence: conf,
                    lines: item_lines,
                    needs_escalation: conf < escalation_conf_thresh,
                });
                i = j;
                continue;
            }
            if is_formula_line(&row_lines[0]) {
                // Merge vertically adjacent stacked formula lines (e.g. numerator / fraction / denominator
                // or aligned equation systems) into one unified crop for Math LaTeX escalation.
                let mut math_lines = row_lines;
                let mut j = i + 1;
                while j < rows.len() && rows[j].len() == 1 {
                    let next = &rows[j][0];
                    let prev_bb = math_lines.last().map(|l| l.bbox).unwrap_or(next.bbox);
                    let v_gap = next.bbox.y - prev_bb.bottom();
                    let horiz_overlap = next.bbox.x < prev_bb.right() + median_h * 1.5
                        && next.bbox.right() > prev_bb.x - median_h * 1.5;
                    if v_gap <= median_h * 1.15 && horiz_overlap && is_formula_line(next) {
                        math_lines.push(next.clone());
                        j += 1;
                    } else {
                        break;
                    }
                }
                let bbox = union_lines(&math_lines);
                let conf = avg_confidence(&math_lines);
                let line_strs: Vec<&str> = math_lines.iter().map(|l| l.text.trim()).collect();
                let text = line_strs.join("\n");
                let canonical_latex = crate::math::reconstruct_multiline_math(&line_strs)
                    .unwrap_or_else(|| crate::math::text_to_canonical_latex(&text));
                blocks.push(DocumentBlock {
                    kind: BlockKind::Formula {
                        latex: (!canonical_latex.is_empty()).then_some(canonical_latex),
                    },
                    bbox,
                    text,
                    confidence: conf,
                    lines: math_lines,
                    needs_escalation: true,
                });
                i = j;
                continue;
            }
        }

        // Accumulate a paragraph until a heading, list item, borderless table, or big vertical/column jump.
        let mut para_lines: Vec<TextLine> = row_lines;
        let mut j = i + 1;
        while j < rows.len() {
            if rows[j].len() > 1 {
                break;
            }
            if try_parse_borderless_table(&rows, j, median_h).is_some() {
                break;
            }
            let next = &rows[j][0];
            let Some(prev) = para_lines.last() else { break };
            let v_gap = next.bbox.y - prev.bbox.bottom();
            let col_jump = (next.bbox.x - para_lines[0].bbox.x).abs() > median_h * 5.0
                && v_gap < -median_h;
            if v_gap > median_h * 0.9
                || col_jump
                || classify_heading_level(next, median_h).is_some()
                || classify_list_item(&next.text, next.bbox.x, &lines, median_h).is_some()
                || is_formula_line(next)
            {
                break;
            }
            para_lines.push(next.clone());
            j += 1;
        }

        let bbox = union_lines(&para_lines);
        let conf = avg_confidence(&para_lines);
        let joined = join_paragraph_lines(&para_lines);
        blocks.push(DocumentBlock {
            kind: BlockKind::Paragraph,
            bbox,
            text: joined,
            confidence: conf,
            lines: para_lines,
            needs_escalation: conf < escalation_conf_thresh,
        });
        i = j;
    }

    blocks
}

fn cluster_lines_into_rows(lines: &[TextLine], median_h: f32) -> Vec<Vec<TextLine>> {
    let mut rows: Vec<Vec<TextLine>> = Vec::new();
    for l in lines {
        if let Some(last_row) = rows.last_mut() {
            let ref_y = last_row[0].bbox.center_y();
            let same_band = (l.bbox.center_y() - ref_y).abs() <= median_h * 0.45
                && last_row.last().is_some_and(|prev| (l.bbox.x - prev.bbox.x).abs() < 2000.0);
            // Do not merge into same visual row if we crossed into a new column above the previous line.
            let jumped_up_column = l.bbox.y + median_h * 0.5 < last_row[0].bbox.y;
            if same_band && !jumped_up_column {
                last_row.push(l.clone());
                continue;
            }
        }
        rows.push(vec![l.clone()]);
    }
    rows
}

type BorderlessTableParse = (usize, Vec<Vec<String>>, BBox, Vec<TextLine>);

fn try_parse_borderless_table(
    rows: &[Vec<TextLine>],
    start: usize,
    median_h: f32,
) -> Option<BorderlessTableParse> {
    if start + 2 >= rows.len() {
        return None;
    }
    let mut end = start;
    while end < rows.len() && rows[end].len() >= 2 {
        if end > start {
            let prev_y = rows[end - 1][0].bbox.bottom();
            let cur_y = rows[end][0].bbox.y;
            if cur_y - prev_y > median_h * 2.2 || cur_y < rows[end - 1][0].bbox.y - median_h {
                break;
            }
        }
        end += 1;
    }
    if end - start < 3 {
        return None;
    }

    // Cluster cell X-start positions across all candidate rows to recover column edges.
    let mut xs = Vec::new();
    for r in &rows[start..end] {
        for cell in r {
            xs.push(cell.bbox.x);
        }
    }
    let col_starts = cluster_1d(&xs, median_h * 1.5);
    if col_starts.len() < 2 {
        return None;
    }

    let num_cols = col_starts.len();
    let mut table_rows = Vec::with_capacity(end - start);
    let mut all_lines = Vec::new();

    for r in &rows[start..end] {
        let mut row_cells = vec![String::new(); num_cols];
        for cell in r {
            let mut best_c = 0usize;
            let mut best_d = f32::INFINITY;
            for (ci, &cs) in col_starts.iter().enumerate() {
                let d = (cell.bbox.x - cs).abs();
                if d < best_d {
                    best_d = d;
                    best_c = ci;
                }
            }
            if !row_cells[best_c].is_empty() {
                row_cells[best_c].push(' ');
            }
            row_cells[best_c].push_str(cell.text.trim());
            all_lines.push(cell.clone());
        }
        table_rows.push(row_cells);
    }

    let bbox = union_lines(&all_lines);
    Some((end, table_rows, bbox, all_lines))
}

fn classify_heading_level(line: &TextLine, median_h: f32) -> Option<u8> {
    let text = line.text.trim();
    if text.is_empty() || text.len() > 110 {
        return None;
    }
    if text.ends_with('.') || text.ends_with(',') || text.ends_with(';') {
        return None;
    }
    let ratio = line.bbox.height / median_h.max(1.0);
    if ratio >= 1.65 {
        Some(1)
    } else if ratio >= 1.40 {
        Some(2)
    } else if ratio >= 1.24 {
        Some(3)
    } else {
        None
    }
}

fn classify_list_item(
    text: &str,
    x: f32,
    all_lines: &[TextLine],
    median_h: f32,
) -> Option<(bool, u8)> {
    let t = text.trim_start();
    let is_bullet = t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("• ")
        || t.starts_with("▪ ")
        || t.starts_with("– ")
        || t.starts_with("— ")
        || t.starts_with("[ ] ")
        || t.starts_with("[x] ")
        || t.starts_with("[X] ");
    let is_ordered = if let Some(dot_pos) = t.find(". ") {
        dot_pos > 0 && dot_pos <= 4 && t[..dot_pos].chars().all(|c| c.is_ascii_digit())
    } else if let Some(paren_pos) = t.find(") ") {
        paren_pos > 0 && paren_pos <= 3 && t[..paren_pos].chars().all(|c| c.is_ascii_alphanumeric())
    } else {
        false
    };
    if !is_bullet && !is_ordered {
        return None;
    }
    let min_x = all_lines
        .iter()
        .map(|l| l.bbox.x)
        .fold(f32::INFINITY, f32::min);
    let indent = (((x - min_x).max(0.0)) / (median_h * 1.5)).floor().min(4.0) as u8;
    Some((is_ordered, indent))
}

fn is_formula_line(line: &TextLine) -> bool {
    crate::math::is_formula_text(&line.text)
}

fn classify_escalation(
    blk: &DocumentBlock,
    conf_thresh: f32,
) -> Option<(EscalationReason, f32)> {
    match &blk.kind {
        BlockKind::Formula { .. } => Some((EscalationReason::MathFormula, blk.confidence)),
        BlockKind::Table { .. } if blk.confidence < conf_thresh => {
            Some((EscalationReason::ComplexTable, blk.confidence))
        }
        _ if blk.confidence < conf_thresh => {
            Some((EscalationReason::LowConfidence, blk.confidence))
        }
        _ => None,
    }
}

fn union_lines(lines: &[TextLine]) -> BBox {
    let mut b = lines[0].bbox;
    for l in &lines[1..] {
        b = b.union(&l.bbox);
    }
    b
}

fn avg_confidence(lines: &[TextLine]) -> f32 {
    if lines.is_empty() {
        return 0.0;
    }
    lines.iter().map(|l| l.confidence).sum::<f32>() / lines.len() as f32
}

fn join_paragraph_lines(lines: &[TextLine]) -> String {
    let mut out = String::new();
    for line in lines {
        let t = line.text.trim();
        if t.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(t);
        } else if out.ends_with('-')
            && t.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        {
            out.pop();
            out.push_str(t);
        } else {
            out.push(' ');
            out.push_str(t);
        }
    }
    out
}

fn format_table_text(rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if cols == 0 {
        return String::new();
    }
    let mut out = String::new();
    for (ri, row) in rows.iter().enumerate() {
        out.push('|');
        for ci in 0..cols {
            let cell = row.get(ci).map(|s| s.as_str()).unwrap_or("");
            out.push(' ');
            out.push_str(cell);
            out.push_str(" |");
        }
        out.push('\n');
        if ri == 0 {
            out.push('|');
            for _ in 0..cols {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    out.trim_end().to_string()
}

#[allow(dead_code)]
fn compare_reading_boxes(a: &BBox, b: &BBox) -> std::cmp::Ordering {
    // If horizontally separated into distinct columns with vertical overlap, left column comes first.
    let y_overlap = (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0.0);
    let min_h = a.height.min(b.height).max(1.0);
    if y_overlap > min_h * 0.3 && (a.right() < b.x - 12.0 || b.right() < a.x - 12.0) {
        return a.x.total_cmp(&b.x);
    }
    let dy = a.y - b.y;
    if dy.abs() < 8.0 {
        a.x.total_cmp(&b.x)
    } else {
        a.y.total_cmp(&b.y)
    }
}

/// Stitch multiple sequentially processed pages into a coherent document:
/// - Strips repeated running headers/footers across pages (Unlimited-OCR long-horizon strength).
/// - Joins paragraphs split across page breaks.
pub fn stitch_pages(mut pages: Vec<OcrPage>, strip_headers_footers: bool) -> Vec<OcrPage> {
    if strip_headers_footers && pages.len() >= 2 {
        let mut first_texts: Vec<Option<String>> = Vec::with_capacity(pages.len());
        let mut last_texts: Vec<Option<String>> = Vec::with_capacity(pages.len());
        for p in &pages {
            first_texts.push(
                p.blocks
                    .first()
                    .filter(|b| b.bbox.y < p.height as f32 * 0.14)
                    .map(|b| normalize_header_footer(&b.text)),
            );
            last_texts.push(
                p.blocks
                    .last()
                    .filter(|b| b.bbox.bottom() > p.height as f32 * 0.86)
                    .map(|b| normalize_header_footer(&b.text)),
            );
        }

        let repeated_header = find_repeated_text(&first_texts);
        let repeated_footer = find_repeated_text(&last_texts);

        for p in &mut pages {
            if let Some(ref hdr) = repeated_header
                && p.blocks
                    .first()
                    .is_some_and(|b| &normalize_header_footer(&b.text) == hdr)
                {
                    p.blocks.remove(0);
                }
            if let Some(ref ftr) = repeated_footer
                && p.blocks
                    .last()
                    .is_some_and(|b| &normalize_header_footer(&b.text) == ftr)
                {
                    p.blocks.pop();
                }
        }
    }

    // Cross-page hyphenated / dangling paragraph stitching.
    for i in 0..pages.len().saturating_sub(1) {
        let (left, right) = pages.split_at_mut(i + 1);
        let prev_page = &mut left[i];
        let next_page = &mut right[0];
        if let (Some(prev_blk), Some(next_blk)) = (prev_page.blocks.last_mut(), next_page.blocks.first())
            && matches!(prev_blk.kind, BlockKind::Paragraph)
                && matches!(next_blk.kind, BlockKind::Paragraph)
            {
                let ends_sentence = prev_blk
                    .text
                    .trim_end()
                    .chars()
                    .last()
                    .is_some_and(|c| ".!?:\"')".contains(c));
                let starts_lower = next_blk
                    .text
                    .trim_start()
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_lowercase());
                if !ends_sentence && starts_lower {
                    let next_removed = next_page.blocks.remove(0);
                    if prev_blk.text.ends_with('-') {
                        prev_blk.text.pop();
                    } else {
                        prev_blk.text.push(' ');
                    }
                    prev_blk.text.push_str(next_removed.text.trim_start());
                }
            }
    }

    pages
}

fn normalize_header_footer(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| if c.is_ascii_digit() { '#' } else { c })
        .collect::<String>()
        .to_ascii_lowercase()
}

fn find_repeated_text(items: &[Option<String>]) -> Option<String> {
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for item in items.iter().flatten() {
        if !item.is_empty() && item.len() <= 96 {
            *counts.entry(item.clone()).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, c)| *c >= 2)
        .max_by_key(|(_, c)| *c)
        .map(|(k, _)| k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{OcrPreset, TimingReport};

    fn mk_line(text: &str, x: f32, y: f32, w: f32, h: f32, conf: f32) -> TextLine {
        let bbox = BBox::new(x, y, w, h);
        TextLine {
            text: text.to_string(),
            confidence: conf,
            bbox,
            quad: Quad::from_bbox(bbox),
            angle_deg: 0.0,
            escalated: false,
            is_formula_candidate: false,
        }
    }

    #[test]
    fn xy_cut_orders_two_columns_left_then_right() {
        let lines = vec![
            mk_line("Right col top", 420.0, 50.0, 180.0, 20.0, 0.96),
            mk_line("Left col top", 40.0, 50.0, 180.0, 20.0, 0.96),
            mk_line("Right col bottom", 420.0, 90.0, 180.0, 20.0, 0.95),
            mk_line("Left col bottom", 40.0, 90.0, 180.0, 20.0, 0.95),
        ];
        let ordered = xy_cut_order(&lines, 20.0, 0);
        let texts: Vec<&str> = ordered.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            texts,
            vec![
                "Left col top",
                "Left col bottom",
                "Right col top",
                "Right col bottom"
            ]
        );
    }

    #[test]
    fn reconstructs_borderless_table_and_headings_and_formulas() {
        let mask = GrayImage::new(800, 600);
        let lines = vec![
            mk_line("Project Notes", 40.0, 20.0, 240.0, 38.0, 0.98),
            mk_line("- First bullet", 40.0, 80.0, 160.0, 20.0, 0.95),
            // 3x2 borderless table
            mk_line("Item", 40.0, 140.0, 60.0, 20.0, 0.96),
            mk_line("Qty", 260.0, 140.0, 50.0, 20.0, 0.96),
            mk_line("Apples", 40.0, 175.0, 80.0, 20.0, 0.95),
            mk_line("12", 260.0, 175.0, 30.0, 20.0, 0.95),
            mk_line("Bananas", 40.0, 210.0, 90.0, 20.0, 0.94),
            mk_line("7", 260.0, 210.0, 20.0, 20.0, 0.94),
            // Formula line
            mk_line("E = mc^2", 40.0, 280.0, 120.0, 22.0, 0.85),
        ];

        let (blocks, cands) = reconstruct_page_layout(lines, &mask, 0.78);
        assert!(matches!(blocks[0].kind, BlockKind::Heading { level: 1 }));
        assert!(matches!(blocks[1].kind, BlockKind::ListItem { ordered: false, .. }));
        assert!(matches!(blocks[2].kind, BlockKind::Table { .. }));
        assert!(matches!(blocks[3].kind, BlockKind::Formula { .. }));
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].reason, EscalationReason::MathFormula);
    }

    #[test]
    fn stitches_pages_and_strips_repeated_headers() {
        let make_page = |idx: usize, hdr: &str, body: &str| OcrPage {
            page_index: idx,
            width: 800,
            height: 1000,
            skew_angle_deg: 0.0,
            detected_preset: OcrPreset::Document,
            blocks: vec![
                DocumentBlock {
                    kind: BlockKind::Paragraph,
                    bbox: BBox::new(40.0, 30.0, 200.0, 20.0),
                    text: hdr.to_string(),
                    confidence: 0.95,
                    lines: vec![],
                    needs_escalation: false,
                },
                DocumentBlock {
                    kind: BlockKind::Paragraph,
                    bbox: BBox::new(40.0, 200.0, 500.0, 60.0),
                    text: body.to_string(),
                    confidence: 0.95,
                    lines: vec![],
                    needs_escalation: false,
                },
            ],
            raw_lines: vec![],
            escalation_candidates: vec![],
            timing: TimingReport::default(),
        };

        let pages = vec![
            make_page(0, "Quarterly Report - Page 1", "This sentence continues"),
            make_page(1, "Quarterly Report - Page 2", "onto the next page."),
        ];
        let stitched = stitch_pages(pages, true);
        assert_eq!(stitched[0].blocks.len(), 1);
        assert_eq!(
            stitched[0].blocks[0].text,
            "This sentence continues onto the next page."
        );
        assert_eq!(stitched[1].blocks.len(), 0);
    }

    #[test]
    fn detects_stem_chemistry_calculus_and_merges_stacked_equations() {
        let l1 = mk_line("f(x) = sin(x) + x^2", 80.0, 40.0, 220.0, 24.0, 0.90);
        let l2 = mk_line("dy/dx = cos(x) + 2x", 80.0, 70.0, 220.0, 24.0, 0.89);
        let l3 = mk_line("2 H2 + O2 -> 2 H2O", 80.0, 160.0, 220.0, 24.0, 0.91);
        assert!(is_formula_line(&l1));
        assert!(is_formula_line(&l2));
        assert!(is_formula_line(&l3));
        assert!(!is_formula_line(&mk_line("Die Photosynthese findet in den Chloroplasten statt.", 80.0, 220.0, 400.0, 24.0, 0.95)));

        let gray = GrayImage::from_pixel(600, 300, image::Luma([255u8]));
        let (blocks, _) = reconstruct_page_layout(vec![l1, l2, l3], &gray, 0.85);
        assert_eq!(blocks.len(), 2, "stacked calculus lines should merge into 1 formula block");
        assert!(matches!(blocks[0].kind, BlockKind::Formula { .. }));
        assert_eq!(blocks[0].lines.len(), 2);
        assert!(matches!(blocks[1].kind, BlockKind::Formula { .. }));
    }
}
