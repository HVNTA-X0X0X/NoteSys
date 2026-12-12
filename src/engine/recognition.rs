//! Recognize vector ink with the handwriting language pack installed on Windows.
use crate::model::ink::{Aabb, RecognizedInkSpan, Stroke};
use std::collections::HashMap;
use windows::Foundation::{Collections::IIterable, Point};
use windows::UI::Input::Inking::{
    InkRecognitionTarget, InkRecognizerContainer, InkStrokeBuilder, InkStrokeContainer,
};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::Result;

pub fn recognize(strokes: &[Stroke]) -> std::result::Result<Vec<RecognizedInkSpan>, String> {
    // Called on a fresh worker thread. Balance every successful apartment initialization.
    // SAFETY: WinRT RoInitialize/RoUninitialize paired symmetrically on a dedicated worker thread.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|e| e.to_string())?;
    let result = run(strokes);
    // SAFETY: WinRT RoInitialize/RoUninitialize paired symmetrically on a dedicated worker thread.
    unsafe { RoUninitialize() };
    result.map_err(|e| format!("Windows handwriting recognition: {e}"))
}

fn run(strokes: &[Stroke]) -> Result<Vec<RecognizedInkSpan>> {
    let recognizer = InkRecognizerContainer::new()?;
    if recognizer.GetRecognizers()?.Size()? == 0 {
        return Err(windows::core::Error::new(
            windows::core::HRESULT(-2147467259),
            "Install a handwriting language pack in Windows language settings.",
        ));
    }
    let builder = InkStrokeBuilder::new()?;
    let container = InkStrokeContainer::new()?;
    let mut originals = HashMap::new();
    for stroke in strokes
        .iter()
        .filter(|s| !s.tool.is_highlighter() && !s.samples.is_empty())
    {
        let points: Vec<Point> = stroke
            .samples
            .iter()
            .map(|s| Point {
                X: s.x * 96. / 25.4,
                Y: s.y * 96. / 25.4,
            })
            .collect();
        let points = IIterable::<Point>::try_from(points)?;
        let ink = builder.CreateStroke(&points)?;
        container.AddStroke(&ink)?;
        originals.insert(ink.Id()?, stroke);
    }
    if originals.is_empty() {
        return Ok(Vec::new());
    }
    let matches = recognizer
        .RecognizeAsync(&container, InkRecognitionTarget::All)?
        .get()?;
    let mut spans = Vec::new();
    for i in 0..matches.Size()? {
        let result = matches.GetAt(i)?;
        let candidates = result.GetTextCandidates()?;
        if candidates.Size()? == 0 {
            continue;
        }
        let text = candidates.GetAt(0)?.to_string_lossy();
        let matched = result.GetStrokes()?;
        let mut bounds = Aabb::empty();
        let mut stroke_ids = Vec::new();
        for j in 0..matched.Size()? {
            if let Some(s) = originals.get(&matched.GetAt(j)?.Id()?) {
                bounds = bounds.union(&s.aabb);
                stroke_ids.push(s.id);
            }
        }
        if !stroke_ids.is_empty() {
            let expression = text.replace('×', "*").replace('÷', "/").replace('−', "-");
            let is_math = expression.contains('=')
                || (expression.chars().any(|c| c.is_ascii_digit())
                    && expression.contains(['+', '-', '*', '/', '^'])
                    && expression.chars().all(|c| c.is_ascii_digit() || c.is_whitespace()
                        || "+-*/^.(),xyz".contains(c)));
            let math_solution = is_math.then(|| super::intelligence::solve_math_local(&expression).answer);
            spans.push(RecognizedInkSpan {
                id: uuid::Uuid::new_v4(),
                stroke_ids,
                bounds,
                text,
                is_math,
                math_solution,
            });
        }
    }
    Ok(spans)
}
