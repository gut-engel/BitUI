// The panel every menu and the Control Centre are drawn in: one material,
// one radius, one edge. A menu that did not match the Control Centre would
// make the bar look like two programs.
import QtQuick

Rectangle {
    id: root

    property real originX: 0
    // Keeps the panel on screen when the item that opened it is near the
    // right-hand edge: it slides left rather than hanging off.
    x: Math.max(6, Math.min(originX, (parent ? parent.width : 0) - width - 6))
    y: 6

    radius: 12
    color: Theme.panel
    border.width: 1
    border.color: Theme.panelEdge

    // Comes down from under the bar rather than appearing: the bar is at the
    // top of the screen and the panel belongs to it.
    opacity: 0
    transform: Translate { id: slide; y: -6 }
    Component.onCompleted: {
        opacity = 1
        slide.y = 0
    }
    Behavior on opacity { NumberAnimation { duration: 110; easing.type: Easing.OutCubic } }
}
