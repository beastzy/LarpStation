//! White, resolution-independent silhouettes for the Settings directory.
use cairo::{Context, LineCap, LineJoin};
use std::f64::consts::{PI, TAU};

pub(super) fn paint(cr: &Context, category: usize, x: f64, y: f64, side: f64) -> Result<(), cairo::Error> {
    cr.save()?;
    // Cairo arcs otherwise connect to the previous label's text origin.
    cr.new_path();
    cr.translate(x, y);
    cr.scale(side / 24., side / 24.);
    cr.set_source_rgb(1., 1., 1.);
    cr.set_line_width(2.);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    let line = |points: &[(f64, f64)]| {
        cr.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            cr.line_to(x, y);
        }
    };
    match category {
        0 => {
            super::rounded(cr, -11., -8., 22., 14., 1.5);
            line(&[(-6., 9.), (6., 9.)]);
            cr.stroke()?;
        }
        1 => {
            line(&[(0., -11.), (10., -6.), (0., -1.), (-10., -6.)]);
            line(&[(-10., -4.), (-1., 0.5), (-1., 11.), (-10., 6.5)]);
            line(&[(10., -4.), (1., 0.5), (1., 11.), (10., 6.5)]);
            cr.fill()?;
        }
        2 => {
            cr.arc(0., 0., 10., 0., TAU);
            line(&[(0., 0.), (0., 5.)]);
            cr.stroke()?;
            cr.arc(0., -4., 1.5, 0., TAU);
            cr.fill()?;
        }
        3 => {
            cr.arc(0., 2., 10., 0.84 * PI, 2.16 * PI);
            line(&[(0., 2.), (4., -4.)]);
            cr.stroke()?;
            cr.arc(0., 2., 2.5, 0., TAU);
            cr.fill()?;
        }
        4 => {
            cr.arc(0., 0., 10.5, 0., TAU);
            line(&[(-6., -3.), (0., -1.), (6., -3.)]);
            line(&[(0., -1.), (0., 2.)]);
            line(&[(-3.5, 7.), (0., 2.), (3.5, 7.)]);
            cr.stroke()?;
            cr.arc(0., -5., 1.8, 0., TAU);
            cr.fill()?;
        }
        5 => {
            line(&[
                (-10., -1.),
                (0., -10.),
                (10., -1.),
                (10., 9.),
                (3., 9.),
                (3., 2.),
                (-3., 2.),
                (-3., 9.),
                (-10., 9.),
            ]);
            cr.fill()?;
        }
        6 => {
            line(&[
                (-11., -4.),
                (-6., -4.),
                (0., -9.),
                (0., 9.),
                (-6., 4.),
                (-11., 4.),
            ]);
            cr.fill()?;
            for radius in [6., 10.5] {
                cr.arc(0., 0., radius, -0.92, 0.92);
                cr.stroke()?;
            }
        }
        7 => {
            cr.move_to(-9., 6.);
            cr.curve_to(-4., 0., -10., -9., 0., -10.);
            cr.curve_to(10., -9., 4., 0., 9., 6.);
            cr.fill()?;
            cr.arc(0., 8., 2.6, 0., PI);
            cr.fill()?;
        }
        8 => {
            for r in [5., 10., 15.] {
                cr.new_sub_path();
                cr.arc(0., 7., r, -0.76 * PI, -0.24 * PI);
            }
            cr.stroke()?;
            cr.arc(0., 7., 1.8, 0., TAU);
            cr.fill()?;
        }
        _ => (),
    }
    cr.restore()
}

#[test]
fn icons_do_not_join_the_previous_text_position() {
    for category in 0..super::SETTINGS.len() {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 64, 128).unwrap();
        {
            let cr = Context::new(&surface).unwrap();
            cr.move_to(60., 8.);
            paint(&cr, category, 32., 96., 48.).unwrap();
        }
        let stride = surface.stride() as usize;
        assert!(surface.data().unwrap()[..64 * stride].iter().all(|&v| v == 0));
    }
}
