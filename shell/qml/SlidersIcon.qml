// The Control Centre's own button: two switches, as on the desktop BitUI's
// look is drawn from. Rectangles rather than a path, so the two pills stay
// on the pixel grid in a 28px bar.
import QtQuick

Item {
    id: root

    property color color: "black"

    implicitWidth: 16
    implicitHeight: 16

    Column {
        anchors.centerIn: parent
        spacing: root.height * 0.18

        Repeater {
            model: 2
            Rectangle {
                width: root.width * 0.86
                height: root.height * 0.34
                radius: height / 2
                color: "transparent"
                border.width: 1.3
                border.color: root.color

                Rectangle {
                    width: parent.height * 0.52
                    height: width
                    radius: width / 2
                    color: root.color
                    anchors.verticalCenter: parent.verticalCenter
                    // The top switch is on, the bottom one off: the icon has
                    // to read as switches rather than as two pills.
                    x: index === 0 ? parent.width - width - parent.height * 0.24
                                   : parent.height * 0.24
                }
            }
        }
    }
}
