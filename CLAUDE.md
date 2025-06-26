# crispx

Recovers original pixel art from upscaled AI-generated images by detecting the underlying pixel grid and downscaling.

## Dev notes
- use bun instead of node
- lets maintain a single code path, dont add new flags for new strategies, but flags/options are ok for parameters