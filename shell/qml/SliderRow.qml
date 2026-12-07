// A Control Centre slider: a tall pill that fills from the left, with its
// icon inside the fill. Dragging anywhere on it sets the value, as the
// originals do — a thumb to find would be a worse target than the whole bar.
import QtQuick

Item {
    id: root

    property string label: ""
    property string icon: ""
    property int value: 0
    property int minimum: 0
    property bool available: true

    signal moved(int value)

    implicitHeight: label === "" ? 30 : 48
    implicitWidth: 260
    opacity: available ? 1.0 : 0.45

    Text {
        id: caption
        text: root.label
        visible: root.label !== ""
        font.pixelSize: 12
        font.weight: Font.DemiBold
        color: Theme.label
    }

    Rectangle {
        id: track
        anchors.bottom: parent.bottom
        width: parent.width
        height: 26
        radius: 13
        color: Theme.track

        Rectangle {
            id: fill
            width: Math.max(height, track.width * Math.max(0, Math.min(100, root.value)) / 100)
            height: track.height
            radius: track.radius
            color: Theme.dark ? "#E8E8EA" : "#FFFFFF"
            Behavior on width {
                enabled: !drag.pressed
                NumberAnimation { duration: 90 }
            }
        }

        Glyph {
            anchors.left: track.left
            anchors.leftMargin: 6
            anchors.verticalCenter: track.verticalCenter
            width: 15
            height: 15
            name: root.icon
            // Sits in the filled part when there is any, so it is always
            // legible: dark on the fill, light on the empty track.
            color: fill.width > 26 ? (Theme.dark ? "#1F1F21" : "#3C3C43") : Theme.label
        }

        MouseArea {
            id: drag
            anchors.fill: parent
            enabled: root.available
            property int lastSent: -1

            function sendFor(x) {
                const fraction = Math.max(0, Math.min(1, x / track.width))
                const wanted = Math.max(root.minimum, Math.round(fraction * 100))
                if (wanted !== lastSent) {
                    lastSent = wanted
                    root.moved(wanted)
                }
            }

            onPressed: (event) => sendFor(event.x)
            onPositionChanged: (event) => {
                if (pressed) {
                    sendFor(event.x)
                }
            }
            onReleased: lastSent = -1
        }
    }
}
