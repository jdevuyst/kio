# nonportable-output-path

Build output paths may overlap on another filesystem.

Two configured destinations become equal, or one falls inside the other, under case-insensitive Unicode comparison. For example, `out/Render` and `out/render` can be separate directories on one disk and the same directory on another. Give each target a distinct output directory if the tree will be built or copied across platforms.
