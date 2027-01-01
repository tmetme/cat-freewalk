//! Recognise two nearby loops of the pointer itself. Looking at the yaw of
//! a slow character would miss circles (or count its own catch-up turns).
use crate::motion::Point;
use std::{collections::VecDeque, f32::consts::TAU};

#[derive(Clone, Debug)]
struct Lap {
    center: Point,
    radius: f32,
    clockwise: bool,
    end: f64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Circle {
    path: VecDeque<(f64, Point)>,
    previous: Option<Lap>,
}

impl Circle {
    pub fn reset(&mut self) {
        self.path.clear();
        self.previous = None;
    }

    /// Returns the number of consecutive laps just completed, or zero when
    /// this sample is still between lap boundaries.
    pub fn push(&mut self, pos: Point, now: f64) -> u8 {
        if let Some(&(time, last)) = self.path.back() {
            // A slow display can batch several useful samples in one tick.
            let spacing = if now - time < 0.01 { 14. } else { 3. };
            if now - time > 0.35 {
                self.reset();
            } else if (pos - last).len() < spacing {
                return 0;
            }
        }
        while self.path.len() >= 240 || self.path.front().is_some_and(|(t, _)| now - t > 2.6) {
            self.path.pop_front();
        }
        let lap = self.lap_ending_at(pos, now);
        if lap.is_some() {
            self.path.clear();
        }
        self.path.push_back((now, pos));
        let Some(lap) = lap else { return 0 };
        if self.previous.as_ref().is_some_and(|prev| {
            now - prev.end < 2.8
                && prev.clockwise == lap.clockwise
                && (prev.center - lap.center).len() < (prev.radius + lap.radius) * 0.5
        }) {
            self.reset();
            return 2;
        }
        self.previous = Some(lap);
        1
    }

    fn lap_ending_at(&self, pos: Point, now: f64) -> Option<Lap> {
        // Search suffixes so the approach to the first loop doesn't matter.
        // Translate to the endpoint: closing the polygon contributes zero
        // signed area. 4πA/P² is 1 for a circle, near zero for a shake.
        let mut last = Point::default();
        let mut moment = Point::default();
        let mut arc = 0.;
        let mut twice_area = 0.;
        for (i, &(_, point)) in self.path.iter().rev().enumerate() {
            let p = point - pos;
            let length = (last - p).len();
            twice_area += p.0 * last.1 - last.0 * p.1;
            moment = moment + (p + last) * (length * 0.5);
            arc += length;
            last = p;
            if i < 3 || arc < 50. {
                continue;
            }
            let gap = p.len();
            let perimeter = arc + gap;
            // A lap with only 4–6 segments can miss the start by half a
            // sample. The closing chord and a drifting centre also reduce
            // the enclosed area. Keep a stricter test for denser paths.
            let (tolerance, roundness) = match i {
                3..=5 => (0.125, 0.35),
                6..=9 => (0.1, 0.48),
                _ => (0.06, 0.61),
            };
            if gap < tolerance * arc && TAU * twice_area.abs() > roundness * perimeter * perimeter {
                return Some(Lap {
                    center: pos + (moment + p * (gap * 0.5)) * (1. / perimeter),
                    radius: perimeter / TAU,
                    clockwise: twice_area > 0.,
                    end: now,
                });
            }
        }
        None
    }
}
