// Turning the shell's two QML windows into layer-shell surfaces.
//
// The bar is anchored across the top with an exclusive zone, so the
// compositor keeps windows out of it. The popover window — menus and the
// Control Centre — is a full-screen surface on the overlay layer, created
// only while something is open: a click anywhere in it that misses the
// panel closes it, which is how a menu is dismissed without the keyboard
// focus or the pointer grab that an `xdg_popup` would need.
//
// Both are plain layer surfaces, which is what makes the bar behave the same
// nested inside another desktop as it does on the hardware: the only thing
// it asks of the compositor is `wlr-layer-shell-v1`.
#pragma once

#include <QObject>

class QQuickWindow;

namespace BitUI {

class Panels : public QObject
{
    Q_OBJECT

public:
    explicit Panels(QObject *parent = nullptr);

    /// Anchor a window across the top of the screen and reserve `height`
    /// pixels for it. Call before the window is first shown.
    Q_INVOKABLE void anchorBar(QQuickWindow *window, int height);

    /// Fill the screen with a window on the overlay layer that reserves
    /// nothing. Call before the window is first shown.
    Q_INVOKABLE void anchorOverlay(QQuickWindow *window);

    /// Change the strip the bar reserves, for a bar that has resized.
    Q_INVOKABLE void setExclusiveZone(QQuickWindow *window, int height);
};

} // namespace BitUI
