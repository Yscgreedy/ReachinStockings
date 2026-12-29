//! External contact bilateral static solver (#244) and dynamic snapshot replay (#245).
//!
//! Consumes the validated input contract in `reachin_core::external_contact` (#243)
//! without modifying legacy no-obstacle paths or claiming real-world shoe pressure.

pub mod dynamic_replay;
pub mod static_solver;
