use super::state::NoteSysApp;
use crate::model::ink::{ShapeKind, VectorShape};

#[derive(Clone,Copy,PartialEq)]
enum Curve { Sine, Cosine, Tangent, Polynomial, Exponential }

fn segments(curve: Curve, width: f32, height: f32, center: (f32,f32)) -> Vec<Vec<(f32,f32)>> {
    let mut parts = Vec::new();
    let mut path = Vec::new();
    for i in 0..=192 {
        let t = i as f32 / 96.0 - 1.0;
        let x = t*std::f32::consts::PI;
        let y = match curve { Curve::Sine => x.sin(), Curve::Cosine => x.cos(), Curve::Tangent => x.tan(),
            Curve::Polynomial => 2.0*t*t-1.0, Curve::Exponential => 2.0*((t+1.0).exp()-1.0)/(2.0f32.exp()-1.0)-1.0 };
        if y.abs() <= 1.00001 {
            path.push((center.0+t*width*0.5, center.1-y*height*0.5));
        } else if path.len() >= 2 { parts.push(std::mem::take(&mut path)); } else { path.clear(); }
    }
    if path.len() >= 2 {parts.push(path);}
    parts
}

pub fn menu(ui: &mut egui::Ui, app: &mut NoteSysApp) {
    ui.menu_button("Math curve", |ui| {
        let id = ui.id().with("curve-size");
        let (mut width,mut height) = ui.data(|d|d.get_temp::<(f32,f32)>(id)).unwrap_or((75.,30.));
        ui.horizontal(|ui| {ui.label("Width");ui.add(egui::DragValue::new(&mut width).range(5.0..=300.).suffix(" mm"));});
        ui.horizontal(|ui| {ui.label("Height");ui.add(egui::DragValue::new(&mut height).range(5.0..=200.).suffix(" mm"));});
        ui.data_mut(|d|d.insert_temp(id,(width,height)));
        let color = app.tools.active_pen_color();
        let editable = !app.tools.read_only && app.active_doc().is_some_and(|doc|
            !doc.notebook.layers.iter().any(|l|Some(l.id)==doc.notebook.active_layer_id && (l.locked || !l.visible)));
        for (curve,label) in [(Curve::Sine,"Sine"),(Curve::Cosine,"Cosine"),(Curve::Tangent,"Tangent"),(Curve::Polynomial,"Quadratic"),(Curve::Exponential,"Exponential")] {
            if ui.add_enabled(editable,egui::Button::new(label)).clicked() && let Some(doc) = app.active_doc_mut() {
                let idx = doc.active_page;
                let Some(page) = doc.notebook.pages.get(idx) else {return};
                let (w,h) = (page.width_mm,page.height_mm);
                let origin = if doc.notebook.kind == crate::model::document::DocumentKind::Whiteboard {(0.,0.)} else {(w/2.,h/2.)};
                let parts = segments(curve,width.min(w),height.min(h),origin);
                doc.push_undo_snapshot(idx);
                for points in parts {
                    let mut shape = VectorShape::simple(ShapeKind::Polyline,points,color,None,0.55);
                    shape.layer_id = doc.notebook.active_layer_id;
                    doc.notebook.pages[idx].shapes.push(shape);
                }
                doc.notebook.pages[idx].bump_shape();
                ui.close_menu();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tangent_does_not_join_branches_across_a_pole() {
        let branches = segments(Curve::Tangent,80.,30.,(40.,15.));
        assert_eq!(branches.len(),3);
        for branch in branches { assert!(branch.windows(2).all(|p|(p[1].0-p[0].0).abs()<1.)); }
    }
}
