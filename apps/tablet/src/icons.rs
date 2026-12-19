//! Line icons drawn with the painter on a 24-unit grid, 2-unit stroke.
//! Vector rather than font glyphs: Inter lacks most of them and nothing else is bundled.

use std::f32::consts::TAU;

use egui::{Color32, Painter, Pos2, Shape, Stroke, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Search,
    Close,
    Backspace,
    ChevronDown,
    ChevronUp,
    ChevronLeft,
    ChevronRight,
    Gear,
    Plus,
    Info,
    Sync,
    Offline,
    Check,
    Warning,
    Pencil,
    Undo,
    Trash,
    Drop,
    Star,
    Lock,
}

/// Paints `icon` centred on `center`, `size` points wide and high.
pub fn paint(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let unit = size / 24.0;
    let p = |x: f32, y: f32| center + (vec2(x, y) - vec2(12.0, 12.0)) * unit;
    let stroke = Stroke::new((2.0 * unit).max(1.5), color);
    let line = |points: &[(f32, f32)]| {
        painter.line(points.iter().map(|&(x, y)| p(x, y)).collect(), stroke);
    };
    let closed = |points: &[(f32, f32)]| {
        painter.add(Shape::closed_line(
            points.iter().map(|&(x, y)| p(x, y)).collect(),
            stroke,
        ));
    };
    // Points on a circle; angles in turns, clockwise from 12 o'clock.
    let arc = |cx: f32, cy: f32, r: f32, from: f32, to: f32| -> Vec<Pos2> {
        (0..=16)
            .map(|i| {
                let a = TAU * (from + (to - from) * i as f32 / 16.0);
                p(cx + r * a.sin(), cy - r * a.cos())
            })
            .collect()
    };

    match icon {
        Icon::Search => {
            painter.circle_stroke(p(10.5, 10.5), 6.5 * unit, stroke);
            line(&[(15.5, 15.5), (20.5, 20.5)]);
        }
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::Backspace => {
            closed(&[
                (8.0, 5.0),
                (21.5, 5.0),
                (21.5, 19.0),
                (8.0, 19.0),
                (2.0, 12.0),
            ]);
            line(&[(11.5, 9.0), (17.5, 15.0)]);
            line(&[(17.5, 9.0), (11.5, 15.0)]);
        }
        Icon::ChevronDown => line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        Icon::ChevronUp => line(&[(6.0, 15.0), (12.0, 9.0), (18.0, 15.0)]),
        Icon::ChevronLeft => line(&[(15.0, 6.0), (9.0, 12.0), (15.0, 18.0)]),
        Icon::ChevronRight => line(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)]),
        Icon::Gear => {
            painter.circle_stroke(p(12.0, 12.0), 3.0 * unit, stroke);
            painter.circle_stroke(p(12.0, 12.0), 7.0 * unit, stroke);
            for i in 0..8 {
                let a = TAU * i as f32 / 8.0;
                let (sin, cos) = a.sin_cos();
                line(&[
                    (12.0 + 7.0 * sin, 12.0 - 7.0 * cos),
                    (12.0 + 10.0 * sin, 12.0 - 10.0 * cos),
                ]);
            }
        }
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Info => {
            painter.circle_stroke(p(12.0, 12.0), 9.0 * unit, stroke);
            line(&[(12.0, 11.0), (12.0, 16.5)]);
            painter.circle_filled(p(12.0, 7.6), 1.3 * unit, color);
        }
        Icon::Sync => {
            // Two arcs chasing each other, each ending in the corner of an L-shaped arrowhead.
            for (from, tip, head) in [
                (0.80, 1.20, [(19.6, 4.0), (19.6, 9.5), (14.1, 9.5)]),
                (0.30, 0.70, [(4.4, 20.0), (4.4, 14.5), (9.9, 14.5)]),
            ] {
                painter.line(arc(12.0, 12.0, 8.0, from, tip), stroke);
                line(&head);
            }
        }
        Icon::Offline => {
            painter.circle_stroke(p(12.0, 12.0), 8.5 * unit, stroke);
            line(&[(6.0, 18.0), (18.0, 6.0)]);
        }
        Icon::Check => line(&[(4.5, 12.5), (9.5, 17.5), (19.5, 6.5)]),
        Icon::Warning => {
            closed(&[(12.0, 3.5), (21.5, 20.0), (2.5, 20.0)]);
            line(&[(12.0, 9.5), (12.0, 14.5)]);
            painter.circle_filled(p(12.0, 17.2), 1.3 * unit, color);
        }
        Icon::Pencil => {
            closed(&[
                (4.0, 20.0),
                (4.0, 16.0),
                (15.0, 5.0),
                (19.0, 9.0),
                (8.0, 20.0),
            ]);
            line(&[(12.5, 7.5), (16.5, 11.5)]);
        }
        Icon::Undo => {
            line(&[(9.0, 14.0), (4.0, 9.0), (9.0, 4.0)]);
            line(&[
                (4.0, 9.0),
                (15.0, 9.0),
                (17.8, 10.2),
                (19.5, 12.5),
                (20.0, 15.0),
                (20.0, 20.0),
            ]);
        }
        Icon::Trash => {
            line(&[(4.0, 7.0), (20.0, 7.0)]);
            line(&[(6.0, 7.0), (7.0, 20.5), (17.0, 20.5), (18.0, 7.0)]);
            line(&[(9.0, 7.0), (9.0, 3.5), (15.0, 3.5), (15.0, 7.0)]);
            line(&[(10.0, 11.0), (10.0, 16.5)]);
            line(&[(14.0, 11.0), (14.0, 16.5)]);
        }
        Icon::Drop => {
            let mut points = vec![p(12.0, 2.5)];
            points.extend(arc(12.0, 14.5, 6.5, 0.16, 0.84));
            painter.add(Shape::closed_line(points, stroke));
        }
        Icon::Star => {
            // A filled star is concave; egui only fills convex paths, so build it from a
            // centre pentagon and five tips.
            let point = |i: usize, r: f32| {
                let a = TAU * i as f32 / 10.0;
                pos2(12.0 + r * a.sin(), 12.0 - r * a.cos())
            };
            let at = |q: Pos2| p(q.x, q.y);
            let inner: Vec<Pos2> = (0..5).map(|i| at(point(2 * i + 1, 4.4))).collect();
            painter.add(Shape::convex_polygon(inner, color, Stroke::NONE));
            for i in 0..5 {
                let tip = vec![
                    at(point(2 * i, 10.5)),
                    at(point(2 * i + 1, 4.4)),
                    at(point((2 * i + 9) % 10, 4.4)),
                ];
                painter.add(Shape::convex_polygon(tip, color, Stroke::NONE));
            }
        }
        Icon::Lock => {
            closed(&[(6.0, 11.0), (18.0, 11.0), (18.0, 20.0), (6.0, 20.0)]);
            let mut shackle = vec![p(8.5, 11.0)];
            shackle.extend(arc(12.0, 8.0, 3.5, 0.75, 1.25));
            shackle.push(p(15.5, 11.0));
            painter.line(shackle, stroke);
        }
    }
}
