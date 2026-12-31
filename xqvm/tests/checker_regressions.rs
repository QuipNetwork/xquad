// Copyright (C) 2026 Postquant Labs Incorporated
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Checker regression tests.
//!
//! The module below pins a checker behaviour that was wrong before xquad
//! 0.6.0. It comes from the remediation work in merge request 246 that
//! followed Aeon's Quip Chain Security Audit (v1.1 final, 2026-11-17), where
//! it was tracked as W1-011. That id appears only here and in the commit
//! messages.
//!
//! | Finding | Behaviour pinned | Fails if it returns |
//! |---|---|---|
//! | W1-011 | A jump whose target lies in a different loop body from the jump is rejected with `JumpAcrossLoopBoundary`, so the VM's loop stack always matches the lexical loop nesting | `jump_span` (a differential against the checker without `JumpSpanPhase`, and the xqcp-compiled fixtures in `fixtures/xqcp/`); unit tests `jump_span_*` (`checker::tests`); the `jump_span_alloc` test target (the phase's heap peak); `xquad/tests/test_checker_jump_span.py` (the rule reaches Python) |

#[path = "checker_regressions/jump_span.rs"]
mod jump_span;
