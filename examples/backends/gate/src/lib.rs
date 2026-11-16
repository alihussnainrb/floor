//! A sample backend on the Floor framework: SAC's gate, cut down. Plate events from the gate's
//! device become visits; a known, allowed vehicle opens the gate; guards see visits.

pub mod model;

floor::app!();
