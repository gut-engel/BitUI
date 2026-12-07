// A Control Centre toggle: an icon in a disc, a name, and what it is doing.
import QtQuick

Rectangle {
    id: root

    property string icon: ""
    property string title: ""
    property string detail: ""
    property bool on: false
    property bool available: true

    signal toggled()

    implicitWidth: 130
    implicitHeight: 54
    radius: 12
    color: Theme.tile
    opacity: available ? 1.0 : 0.45

    Rectangle {
        id: disc
        width: 32
        height: 32
        radius: 16
        anchors.left: parent.left
        anchors.leftMargin: 9
        anchors.verticalCenter: parent.verticalCenter
        color: root.on ? Theme.accent : Theme.track
        Behavior on color { ColorAnimation { duration: 130 } }

        Glyph {
            anchors.centerIn: parent
            width: 18
            height: 18
            name: root.icon
            color: root.on ? Theme.accentLabel : Theme.label
        }
    }

    Column {
        anchors.left: disc.right
        anchors.leftMargin: 9
        anchors.right: parent.right
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        spacing: 1

        Text {
            width: parent.width
            text: root.title
            elide: Text.ElideRight
            font.pixelSize: 12
            font.weight: Font.DemiBold
            color: Theme.label
        }

        Text {
            width: parent.width
            text: root.detail
            elide: Text.ElideRight
            font.pixelSize: 11
            color: Theme.secondaryLabel
            visible: text !== ""
        }
    }

    MouseArea {
        anchors.fill: parent
        enabled: root.available
        onClicked: root.toggled()
    }
}
