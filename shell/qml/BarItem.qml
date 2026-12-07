// One thing in the bar: a menu title, a status reading, a button.
//
// Everything in the bar is the same shape — a hit area as tall as the bar
// with a rounded highlight inside it — so that the pointer never finds a gap
// between two items, and so a menu that is open looks the same as one being
// hovered.
import QtQuick

Item {
    id: root

    property alias content: holder.data
    property int padding: 7
    property bool enabled: true
    // Drawn as though hovered for as long as its menu is open.
    property bool active: false
    property real contentWidth: holder.childrenRect.width

    signal clicked(real screenX)
    signal wheel(int delta)

    implicitWidth: contentWidth + padding * 2
    implicitHeight: parent ? parent.height : 28

    Rectangle {
        anchors.fill: parent
        anchors.topMargin: 2
        anchors.bottomMargin: 2
        radius: 5
        color: !root.enabled ? "transparent"
             : mouse.pressed ? Theme.press
             : (mouse.containsMouse || root.active) ? Theme.hover
             : "transparent"
    }

    Item {
        id: holder
        anchors.centerIn: parent
        width: childrenRect.width
        height: childrenRect.height
        opacity: root.enabled ? 1.0 : 0.4
    }

    MouseArea {
        id: mouse
        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton
        onClicked: {
            if (root.enabled) {
                // Screen coordinates, because the menu it opens lives in a
                // different surface from the item that opened it.
                root.clicked(root.mapToGlobal(0, 0).x)
            }
        }
        onWheel: (event) => root.wheel(event.angleDelta.y)
    }
}
