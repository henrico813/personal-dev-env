//! Keeps what the user decides and what waits on the user. The user
//! decides questions, picks, rules, approval requests, proposals
//! and artifacts.

pub mod adapters;
pub(crate) mod approval_asks;
pub mod asking;
pub mod briefing;
pub mod goals;
pub mod grooming;
pub mod pick_list;
pub(crate) mod question_numbers;
pub(crate) mod questions;
pub mod reading_list;
pub mod request_files;
pub(crate) mod request_match;
pub mod rules;
pub mod waiting_list;
pub mod waits;
