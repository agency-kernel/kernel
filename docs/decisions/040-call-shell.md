# 040. The call shell: one call per tab that outlives page changes

- **Status:** proposed
- **Date:** 2026-12-22

## Context

A session's video call is joined in the page (row f-video-livekit): the call page's block held the LiveKit room. The
app changes pages through the address hash without reloading, but each page change unmounts the page's blocks, so
opening another page (a pupil's file, the report, the calendar) ended the call. The full plan (22 Dec, row
k-call-shell) asks for a call that stays open in a small window while the person opens other pages, with its sound
going on where the device allows, before anything more is built on the call page.

## Decision

1. **One call shell per tab.** A small store outside React (`blocks/video-call/shell.ts`) holds the call under way:
   its room (server and the person's own token, from the join route), the join it came from, the address of the call
   page and the page's strings, and an id of its own. Starting a call ends any other; the same join again keeps the
   call as it is, whatever token the join route gives this time (it mints one on each answer). A call page belongs to
   one join: going straight from one session's call page to another's starts that page afresh, so a room asked for
   one session is never filed under the other.
2. **The root holds the room.** One call dock (`dock.tsx`) is rendered at the root beside the app, never under a
   page or the app's loading, error and update states, so neither a page change nor a page that fails to load
   remounts it: the connection, the remote voices and the person's own camera and microphone go on. The app hands it
   the last shown page's design tokens and navigation pattern. The dock lies below the bottom tabs, drawers and the search dialog, and takes the app's type and colour scheme.
3. **Two sizes.** On the call page the block offers a place for the call; the dock lies over it at full size and the
   place grows to the dock's height. On any other page the dock is a small fixed window (above the bottom tabs on a
   phone, never taller than the screen above it: the cameras scroll, its buttons stay on screen) with the remote cameras,
   Mute, Camera, Share screen (the animator only, as before), "Back to the call" (to the call page's address) and
   "Leave the call". Opening the call page again shows the call under way, with no device test again.
4. **Only leaving ends it.** "Leave the call" (in either size) ends the call and the dock goes; the call page then
   offers a new call. A closed or reloaded tab ends it too (the browser's own rule). A dropped line shows "Try again"
   in the dock as before; reconnecting by itself is row k-call-reconnect.
5. **Sound in the background where the device allows.** The room's media stay in the tab; a desktop browser keeps
   playing them in a background tab. A phone browser may pause a background tab: no service worker, no other window
   and no trick to keep it alive. The native apps are their own row.
6. **The board goes with the call** (row k-call-whiteboard). When the call page's block names the session's board
   routes, the shell carries them and the dock shows the board under the call at full size (hidden in the small
   window), so a page change keeps it too. The board is read from the server when it opens (a late arrival sees the
   whole board) and again when the room's `board` message cannot be shown as it is, and every few seconds in case one
   was lost. Only the server sends to the room (the call's tokens cannot); the page shows only the server's answers.
   Another person's camera is named "Person N", the name the animator lets someone draw by (the provider gets no names).

## Consequences

- Nothing on the server changes for the shell: the join route, the token and its grants (ADR on video, kvl-1 to kvl-8)
  are as before, except that the call's tokens no longer send data to the room (row k-call-whiteboard, server side).
- A page that is not the call page never joins a call; it only shows the one under way.
- One call per tab: two calls at once would need two rooms and two sets of devices, and nobody asked for it.
- Tested in the browser: three page changes keep the same mounted room and its one connection; back to the call (a
  new token) shows the same call at full size; another session's call page and a page that fails to load keep it;
  on a phone the small window and the full-size call leave the tabs free, and with cameras the small window's buttons stay on screen; leaving from the small window ends it (mutations
  `kvs-call-outlives-its-page`, `kvs-same-call-with-a-new-token`, `kvs-one-call-page-per-join`,
  `kvs-call-window-above-the-tabs`, `kvs-call-window-fits-the-screen`, `kvs-tabs-over-the-full-call`).
