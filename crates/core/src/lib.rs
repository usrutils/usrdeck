// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What all parts of usrdeck share: profiles, the plugin messages, drawings and the socket.

pub mod action;
pub mod api;
pub mod block;
pub mod catalog;
pub mod closed;
pub mod crash;
pub mod deck;
pub mod draw;
pub mod effect;
pub mod file;
pub mod folder;
pub mod grant;
pub mod ipc;
pub mod local;
pub mod model;
pub mod notice;
pub mod paths;
pub mod process;
pub mod provider;
pub mod routine;
pub mod show;
pub mod signal;
pub mod sky;
pub mod soundboard;
pub mod span;
pub mod standby;
pub mod stats;
pub mod units;
pub mod version;
pub mod wait;
#[cfg(windows)]
mod windows;
