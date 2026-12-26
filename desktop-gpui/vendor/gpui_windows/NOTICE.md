The files in this directory come from Zed commit `322cd509dcccaee1f6bc44725d270598ae8171ad` under the Apache License, Version 2.0. See `LICENSE-APACHE`.

This tree changes the idle frame pump (with its frame trace and frame stats
files). It also changes `WindowsWindow::zoom` so that it restores an
already-maximized window instead of maximizing it again, matching the macOS
zoom toggle.

The DevSweep backend releases the accessibility adapter on window destruction,
allocates path render targets only for scenes that use them, and starts
monochrome and subpixel glyph atlases with a smaller page. DirectWrite uses
the current font collection on startup and checks for updates on a font miss.
The windowed desktop startup path prepares a single-use DXGI factory during
platform setup. Adapter selection and D3D11 device creation stay on the
original thread. Reconnection and device recovery create fresh factories.
Adapter enumeration requests IDXGIAdapter1 directly. Stationary client and
non-client mouse notifications after keyboard navigation no longer switch
the focused control to mouse styling.
