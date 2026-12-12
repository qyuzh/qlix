//! Launcher keyboard actions.

gpui_kit::actions!(
    launcher,
    [
        /// Selects the next result.
        SelectNext,
        /// Selects the previous result.
        SelectPrev,
        /// Selects the first result.
        SelectFirst,
        /// Selects the last result.
        SelectLast,
        /// Hides the launcher window.
        Hide,
        /// Quits the resident launcher.
        Quit
    ]
);
