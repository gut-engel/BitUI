// One line of a menu: a label, an optional tick, an optional shortcut.
import QtQuick

Item {
    id: root

    property string label: ""
    property string shortcut: ""
    property bool enabled: true
    property bool checked: false
    property bool dangerous: false

    signal activated()

    implicitHeight: 24
    implicitWidth: 170

    Rectangle {
        anchors.fill: parent
        anchors.leftMargin: 5
        anchors.rightMargin: 5
        radius: 5
        color: (mouse.containsMouse && root.enabled) ? Theme.accent : "transparent"
    }

    Glyph {
        id: tick
        anchors.left: parent.left
        anchors.leftMargin: 10
        anchors.verticalCenter: parent.verticalCenter
        width: 11
        height: 11
        visible: root.checked
        name: "check"
        thickness: 2.4
        color: (mouse.containsMouse && root.enabled) ? Theme.accentLabel : Theme.label
    }

    Text {
        anchors.left: parent.left
        anchors.leftMargin: 26
        anchors.right: shortcutLabel.left
        anchors.verticalCenter: parent.verticalCenter
        text: root.label
        elide: Text.ElideRight
        font.pixelSize: 12
        color: !root.enabled ? Theme.secondaryLabel
             : mouse.containsMouse ? Theme.accentLabel
             : root.dangerous ? Theme.warning
             : Theme.label
    }

    Text {
        id: shortcutLabel
        anchors.right: parent.right
        anchors.rightMargin: 12
        anchors.verticalCenter: parent.verticalCenter
        text: root.shortcut
        font.pixelSize: 12
        color: mouse.containsMouse && root.enabled ? Theme.accentLabel : Theme.secondaryLabel
    }

    MouseArea {
        id: mouse
        anchors.fill: parent
        hoverEnabled: true
        onClicked: {
            if (root.enabled) {
                root.activated()
            }
        }
    }
}
