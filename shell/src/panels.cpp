#include "panels.h"

#include <QQuickWindow>

#include <LayerShellQt/Window>

namespace BitUI {

using LayerWindow = LayerShellQt::Window;

Panels::Panels(QObject *parent)
    : QObject(parent)
{
}

void Panels::anchorBar(QQuickWindow *window, int height)
{
    if (!window) {
        return;
    }
    LayerWindow *layer = LayerWindow::get(window);
    if (!layer) {
        return;
    }
    layer->setLayer(LayerWindow::LayerTop);
    layer->setAnchors(LayerWindow::Anchors(LayerWindow::AnchorTop)
                      | LayerWindow::AnchorLeft | LayerWindow::AnchorRight);
    layer->setExclusiveZone(height);
    // The bar never takes the keyboard. Every one of its menus is opened and
    // worked with the pointer, and an application must not lose its typing
    // because the clock was clicked.
    layer->setKeyboardInteractivity(LayerWindow::KeyboardInteractivityNone);
    layer->setScope(QStringLiteral("bitui-menubar"));
}

void Panels::anchorOverlay(QQuickWindow *window)
{
    if (!window) {
        return;
    }
    LayerWindow *layer = LayerWindow::get(window);
    if (!layer) {
        return;
    }
    layer->setLayer(LayerWindow::LayerOverlay);
    layer->setAnchors(LayerWindow::Anchors(LayerWindow::AnchorTop)
                      | LayerWindow::AnchorBottom | LayerWindow::AnchorLeft
                      | LayerWindow::AnchorRight);
    // Reserves nothing: it is in front of everything for as long as it is
    // open, and gone the rest of the time.
    layer->setExclusiveZone(0);
    layer->setKeyboardInteractivity(LayerWindow::KeyboardInteractivityNone);
    layer->setScope(QStringLiteral("bitui-popover"));
}

void Panels::setExclusiveZone(QQuickWindow *window, int height)
{
    if (!window) {
        return;
    }
    if (LayerWindow *layer = LayerWindow::get(window)) {
        layer->setExclusiveZone(height);
    }
}

} // namespace BitUI
