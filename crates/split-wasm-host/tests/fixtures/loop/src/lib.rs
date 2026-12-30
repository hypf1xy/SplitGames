// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Test guest: infinite loop in `before-launch` (fuel trap test).
use crate::splitgames::handler::types;
use wit_bindgen::generate;

generate!({
    path: "../../../../../wit/handler.wit",
    world: "game-handler",
});

struct GuestImpl;

impl Guest for GuestImpl {
    fn before_launch(_ctx: types::SeatContext) -> Result<types::LaunchPatch, types::HandlerError> {
        loop {}
    }
    async fn on_ready(_ctx: types::SeatContext) -> Result<(), types::HandlerError> {
        Ok(())
    }
    async fn on_seat_resized(
        _ctx: types::SeatContext,
        _tile: types::TileRect,
    ) -> Result<types::ResizeAction, types::HandlerError> {
        Ok(types::ResizeAction::None)
    }
    fn on_teardown(_ctx: types::SeatContext) -> Result<(), types::HandlerError> {
        Ok(())
    }
}

export!(GuestImpl);
