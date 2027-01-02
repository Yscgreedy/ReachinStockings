//! External contact bilateral static solver (#244) and offline dynamic
//! continuous-contact replay (#245).
//!
//! Coordinates are canonical right-handed Y-up meters (`+X` left, `+Z` forward).
//! All reported distances and penetration areas are purely geometric clearance
//! metrics — never physical contact pressure or comfort claims.

pub mod dynamic_replay;
pub mod static_solver;
