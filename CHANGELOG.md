# Changelog

## Unreleased

- The memory of a `delay` is counted: `check` tells it, and a patch whose modules would hold over 512 MB is refused
- A patch with over twice the nodes, routes, buses or macros allowed is refused at once, without a look at the rest

## 0.1.0

First release.

- 33 modules and 55 presets for sounds written as JSON patches
- A Rust library and a command line that check, audit, render, measure and vary a patch
- An MCP server with the same checks and renders, and a plugin for Claude Code
- A page that renders presets and patches in the browser
