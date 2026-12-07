// The Control Centre: the settings a session reaches for without opening
// anything, and nothing else.
//
// Every row here is a reading the shell can actually take and a switch it
// can actually throw (`shell/src/system.cpp`). Where the session is not
// allowed to throw one — rfkill without the privileges for it, a backlight
// that is not this session's — the switch goes back to where the kernel says
// it is and says so underneath, rather than moving and lying.
import QtQuick

Popover {
    id: root

    readonly property int panelWidth: 288
    width: panelWidth
    height: body.height + 24

    Column {
        id: body
        y: 12
        x: 12
        width: parent.width - 24
        spacing: 10

        Grid {
            columns: 2
            columnSpacing: 8
            rowSpacing: 8
            width: parent.width

            readonly property real tileWidth: (width - columnSpacing) / 2

            Tile {
                width: parent.tileWidth
                icon: Sys.wifiEnabled ? "wifi" : "wifi-off"
                title: qsTr("Wi-Fi")
                detail: Sys.wifiEnabled ? qsTr("On") : qsTr("Off")
                on: Sys.wifiEnabled
                available: Sys.hasWifi
                onToggled: Sys.wifiEnabled = !Sys.wifiEnabled
            }

            Tile {
                width: parent.tileWidth
                icon: "bluetooth"
                title: qsTr("Bluetooth")
                detail: Sys.bluetoothEnabled ? qsTr("On") : qsTr("Off")
                on: Sys.bluetoothEnabled
                available: Sys.hasBluetooth
                onToggled: Sys.bluetoothEnabled = !Sys.bluetoothEnabled
            }

            Tile {
                width: parent.tileWidth
                icon: "moon"
                title: qsTr("Do Not Disturb")
                // Honest about what it does today: there are no
                // notifications to hold back until ROADMAP M7.
                detail: Sys.doNotDisturb ? qsTr("On") : qsTr("Off")
                on: Sys.doNotDisturb
                onToggled: Sys.doNotDisturb = !Sys.doNotDisturb
            }

            Tile {
                width: parent.tileWidth
                icon: Theme.dark ? "moon" : "sun"
                title: qsTr("Appearance")
                detail: Theme.dark ? qsTr("Dark") : qsTr("Light")
                on: Theme.dark
                // The whole desktop, not just the bar: the compositor owns
                // the appearance and repaints its own window controls with
                // it.
                onToggled: Compositor.theme = Theme.dark ? "light" : "dark"
            }
        }

        SliderRow {
            width: parent.width
            label: qsTr("Display")
            icon: "sun"
            value: Sys.brightness
            // Never all the way off: a screen at zero cannot be turned back
            // up by looking at it.
            minimum: 5
            available: Sys.hasBrightness
            onMoved: (value) => Sys.brightness = value
        }

        SliderRow {
            width: parent.width
            label: qsTr("Sound")
            icon: Sys.muted ? "speaker-muted" : "speaker"
            value: Sys.muted ? 0 : Sys.volume
            available: Sys.hasAudio
            onMoved: (value) => Sys.volume = value
        }

        Rectangle {
            width: parent.width
            height: 1
            color: Theme.hairline
            visible: Sys.hasBattery
        }

        Item {
            width: parent.width
            height: 20
            visible: Sys.hasBattery

            BatteryIcon {
                id: battery
                anchors.verticalCenter: parent.verticalCenter
                percent: Sys.batteryPercent
                charging: Sys.batteryCharging
                color: Theme.label
                warning: Theme.warning
            }

            Text {
                anchors.left: battery.right
                anchors.leftMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                text: Sys.batteryPercent + "%"
                font.pixelSize: 12
                font.weight: Font.DemiBold
                color: Theme.label
            }

            Text {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                text: Sys.batteryFull ? qsTr("Fully charged")
                    : Sys.batteryCharging ? qsTr("Charging")
                    : qsTr("On battery")
                font.pixelSize: 11
                color: Theme.secondaryLabel
            }
        }

        Text {
            width: parent.width
            text: Sys.lastRefusal
            visible: Sys.lastRefusal !== ""
            wrapMode: Text.WordWrap
            font.pixelSize: 11
            color: Theme.warning
        }
    }
}
