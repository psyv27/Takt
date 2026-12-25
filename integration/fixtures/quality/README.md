# Synthetic quality test images

These baseline JPEGs are original deterministic generated color grids, fake text blocks and moving colored shapes. No real camera, user's desktop, photographs, third-party recording, copyrighted asset or personal data was used. They are test-only fixtures; the Accounts release allowlist does not package them. Pillow generated them locally; runtime/CI tests only read the bytes and require no Pillow dependency.

- `motion-light-540-*.jpg`: distinct 960×540 low-bandwidth colored patterns (~12 KiB), for measuring delivered frame rate at the enhanced motion profile.
- `motion-540-*.jpg`: distinct 960×540 high-detail patterns (~56 KiB), for bounded fanout.
- `screen-720-*.jpg`: distinct 1280×720 high-detail text-grid patterns (~80 KiB), for enhanced screen transport.
- `legacy-360.jpg`: 640×360 legacy-compatible pattern (~27 KiB), for mixed-version compatibility.
