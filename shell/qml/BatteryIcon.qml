// The battery, drawn to its own reading: an outline, a nub, and a fill as
// wide as the charge left. Its own component rather than one of `Glyph`'s
// paths because the only part that matters is the part that moves.
import QtQuick

Item {
    id: root

    property int percent: 0
    property bool charging: false
    property color color: "black"
    // Below this, the fill turns to the warning colour — the one reading on
    // the bar that is a problem rather than a state.
    property int lowWater: 20
    property color warning: "red"

    implicitWidth: 25
    implicitHeight: 13

    Rectangle {
        id: shell
        width: parent.width - nub.width - 1.5
        height: parent.height
        radius: height * 0.3
        color: "transparent"
        border.width: 1.2
        border.color: root.color
        opacity: 0.55
    }

    Rectangle {
        id: nub
        width: 2
        height: parent.height * 0.38
        radius: 1
        anchors.verticalCenter: parent.verticalCenter
        anchors.right: parent.right
        color: root.color
        opacity: 0.55
    }

    Rectangle {
        id: fill
        readonly property real inset: 2.2
        x: inset
        anchors.verticalCenter: parent.verticalCenter
        width: Math.max(1.5, (shell.width - inset * 2) * Math.max(0, Math.min(100, root.percent)) / 100)
        height: parent.height - inset * 2
        radius: height * 0.35
        color: (root.percent <= root.lowWater && !root.charging) ? root.warning : root.color
        Behavior on width { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }
    }

    // The charging bolt sits over the fill, in the colour of whatever is
    // behind it, so it reads at any charge level.
    Glyph {
        anchors.centerIn: shell
        width: 11
        height: 11
        visible: root.charging
        name: "bolt"
        color: Theme.dark ? "#1F1F21" : "#FFFFFF"
    }
}
