// BitUI's mark, and the system menu's button: four bits.
import QtQuick

Item {
    id: root

    property color color: "black"

    implicitWidth: 13
    implicitHeight: 13

    Grid {
        anchors.centerIn: parent
        columns: 2
        rows: 2
        spacing: Math.max(1, root.width * 0.18)

        Repeater {
            model: 4
            Rectangle {
                readonly property real unit: (root.width - Math.max(1, root.width * 0.18)) / 2
                width: unit
                height: unit
                radius: unit * 0.28
                color: root.color
                // The fourth bit is the one that is off: a mark with four
                // identical squares reads as a window grid, not as bits.
                opacity: index === 3 ? 0.35 : 1.0
            }
        }
    }
}
