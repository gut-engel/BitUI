// The shell's two surfaces: the bar across the top of every screen, and the
// overlay its menus and Control Centre are drawn in.
//
// The bar is a layer surface with an exclusive zone, so the compositor keeps
// windows out from under it. The overlay is a second layer surface, created
// only while a menu is open and destroyed the moment it closes — which is
// how a click anywhere else dismisses a menu without a pointer grab, and why
// nothing of the shell is in front of an application the rest of the time.
import QtQuick

QtObject {
    id: shell

    // Which popover is open — "", "system", "app", "window", "control" — and
    // the screen x of the item that opened it, so it can hang below it.
    property string open: ""
    property real openX: 0

    function toggle(which, x) {
        if (shell.open === which) {
            shell.open = ""
            return
        }
        shell.openX = x
        shell.open = which
    }

    function close() {
        shell.open = ""
    }

    // --- the bar -----------------------------------------------------------

    property Window bar: Window {
        id: bar

        width: Screen.width
        height: Conf.barHeight
        color: "transparent"
        visible: true

        Component.onCompleted: Panels.anchorBar(bar, Conf.barHeight)

        Rectangle {
            anchors.fill: parent
            color: Theme.bar

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.hairline
            }
        }

        // The notch of a zoomed window rises into this strip and the
        // compositor draws it in front of the bar, so the bar's own content
        // starts to the right of it. Nothing is drawn in the gap: what shows
        // through is the window's own top edge, which is the point.
        Item {
            id: notchGap
            width: Compositor.notchDocked ? Math.max(0, Compositor.notchX + Compositor.notchWidth) : 0
            height: parent.height
            Behavior on width { NumberAnimation { duration: 140; easing.type: Easing.OutCubic } }
        }

        Row {
            id: left
            anchors.left: notchGap.right
            anchors.leftMargin: 4
            height: parent.height
            spacing: 0

            BarItem {
                active: shell.open === "system"
                content: BitMark {
                    color: Theme.label
                    width: 13
                    height: 13
                }
                onClicked: (x) => shell.toggle("system", x)
            }

            BarItem {
                enabled: Compositor.focusedWindow.id !== undefined
                active: shell.open === "app"
                content: Text {
                    text: {
                        const window = Compositor.focusedWindow
                        if (window.appId === undefined) {
                            return "BitUI"
                        }
                        // An app id is a reverse-domain name; the last part
                        // of it is the closest thing to the application's
                        // own name until it publishes a menu that carries
                        // one (ROADMAP M3).
                        const parts = String(window.appId).split(".")
                        const name = parts[parts.length - 1]
                        return name.charAt(0).toUpperCase() + name.slice(1)
                    }
                    font.pixelSize: 12
                    font.weight: Font.DemiBold
                    color: Theme.label
                }
                onClicked: (x) => shell.toggle("app", x)
            }

            BarItem {
                active: shell.open === "window"
                content: Text {
                    text: qsTr("Window")
                    font.pixelSize: 12
                    color: Theme.label
                }
                onClicked: (x) => shell.toggle("window", x)
            }
        }

        // --- the status area ------------------------------------------------

        Row {
            id: status
            anchors.right: parent.right
            anchors.rightMargin: 5
            height: parent.height
            spacing: 0

            Repeater {
                model: Conf.modules

                Loader {
                    height: status.height
                    // A module whose reading the machine cannot give is not
                    // drawn at all: a desktop has no battery module, and a
                    // machine with no radio has no Wi-Fi one.
                    active: {
                        switch (modelData) {
                        case "battery": return Sys.hasBattery
                        case "wifi": return Sys.hasWifi
                        case "bluetooth": return Sys.hasBluetooth
                        case "volume": return Sys.hasAudio
                        default: return true
                        }
                    }
                    sourceComponent: {
                        switch (modelData) {
                        case "clock": return clockModule
                        case "battery": return batteryModule
                        case "wifi": return wifiModule
                        case "bluetooth": return bluetoothModule
                        case "volume": return volumeModule
                        case "doNotDisturb": return dndModule
                        case "controlcentre": return controlModule
                        }
                        return null
                    }
                }
            }
        }

        Component {
            id: clockModule
            BarItem {
                content: Row {
                    spacing: 7
                    Text {
                        text: Sys.dateText
                        font.pixelSize: 12
                        color: Theme.secondaryLabel
                    }
                    Text {
                        text: Sys.timeText
                        font.pixelSize: 12
                        color: Theme.label
                    }
                }
                onClicked: (x) => shell.toggle("control", x - 200)
            }
        }

        Component {
            id: batteryModule
            BarItem {
                content: Row {
                    spacing: 5
                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: Sys.batteryPercent + "%"
                        font.pixelSize: 12
                        color: Theme.label
                    }
                    BatteryIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        percent: Sys.batteryPercent
                        charging: Sys.batteryCharging
                        color: Theme.label
                        warning: Theme.warning
                    }
                }
                onClicked: (x) => shell.toggle("control", x - 200)
            }
        }

        Component {
            id: wifiModule
            BarItem {
                content: Glyph {
                    name: Sys.wifiEnabled ? "wifi" : "wifi-off"
                    color: Theme.label
                    dim: Sys.wifiEnabled ? 1.0 : 0.45
                    width: 16
                    height: 16
                }
                onClicked: (x) => shell.toggle("control", x - 200)
            }
        }

        Component {
            id: bluetoothModule
            BarItem {
                content: Glyph {
                    name: "bluetooth"
                    color: Theme.label
                    dim: Sys.bluetoothEnabled ? 1.0 : 0.4
                    width: 15
                    height: 15
                }
                onClicked: (x) => shell.toggle("control", x - 200)
            }
        }

        Component {
            id: dndModule
            BarItem {
                // Shown only while it is on: an icon for "notifications are
                // not being held back" is an icon that says nothing.
                visible: Sys.doNotDisturb
                width: visible ? implicitWidth : 0
                content: Glyph {
                    name: "moon"
                    color: Theme.accent
                    width: 15
                    height: 15
                }
                onClicked: (x) => shell.toggle("control", x - 200)
            }
        }

        Component {
            id: volumeModule
            BarItem {
                content: Glyph {
                    name: Sys.muted || Sys.volume === 0 ? "speaker-muted" : "speaker"
                    color: Theme.label
                    width: 16
                    height: 16
                }
                onClicked: (x) => shell.toggle("control", x - 200)
                // The one reading in the bar that is worth changing without
                // opening anything.
                onWheel: (delta) => Sys.volume = Sys.volume + (delta > 0 ? 4 : -4)
            }
        }

        Component {
            id: controlModule
            BarItem {
                active: shell.open === "control"
                content: SlidersIcon {
                    color: Theme.label
                    width: 16
                    height: 16
                }
                onClicked: (x) => shell.toggle("control", x - 240)
            }
        }
    }

    // --- the overlay -------------------------------------------------------

    property Window overlay: Window {
        id: overlay

        width: Screen.width
        height: Screen.height
        color: "transparent"
        visible: shell.open !== ""

        Component.onCompleted: Panels.anchorOverlay(overlay)

        // Anything open is worth polling the sound server for; nothing open
        // is not.
        onVisibleChanged: Sys.setWatching(visible)

        // A click that misses the panel closes it, which is what makes this
        // surface exist at all.
        MouseArea {
            anchors.fill: parent
            onClicked: shell.close()
        }

        Loader {
            id: panel
            // The overlay surface starts below the bar, because the bar
            // reserves its strip and this one does not, so the popovers'
            // coordinates are the bar's less that strip.
            width: overlay.width
            height: overlay.height
            active: shell.open !== ""
            sourceComponent: {
                switch (shell.open) {
                case "system": return systemMenu
                case "app": return appMenu
                case "window": return windowMenu
                case "control": return controlCentre
                }
                return null
            }
        }

        Component {
            id: systemMenu
            MenuPanel {
                originX: shell.openX
                items: [
                    { label: qsTr("About BitUI"), enabled: false },
                    { separator: true },
                    { label: Theme.dark ? qsTr("Light Appearance") : qsTr("Dark Appearance"),
                      role: "appearance" },
                    { label: qsTr("Control Centre…"), role: "control" },
                    { separator: true },
                    { label: qsTr("Sleep"), role: "sleep" },
                    { label: qsTr("Restart…"), role: "restart" },
                    { label: qsTr("Shut Down…"), role: "shutdown" },
                    { separator: true },
                    { label: qsTr("Log Out"), shortcut: "⇧⌘E", role: "logout" }
                ]
                onPicked: (item) => {
                    shell.close()
                    switch (item.role) {
                    case "appearance": Compositor.theme = Theme.dark ? "light" : "dark"; break
                    case "control": shell.toggle("control", overlay.width - 300); break
                    case "sleep": Sys.suspend(); break
                    case "restart": Sys.restart(); break
                    case "shutdown": Sys.shutDown(); break
                    case "logout": Compositor.endSession(); break
                    }
                }
            }
        }

        // The focused window's own menu. Until applications publish their
        // menus (ROADMAP M3) this is what BitUI itself can do to a window,
        // which is the four window controls — the same path a click on one
        // of them takes, confirmation dialog included.
        Component {
            id: appMenu
            MenuPanel {
                originX: shell.openX
                readonly property var window: Compositor.focusedWindow
                items: [
                    { label: qsTr("Zoom"), role: "zoom",
                      checked: window.zoomed === true },
                    { label: qsTr("Minimise"), role: "minimize" },
                    { separator: true },
                    { label: qsTr("Close Window"), role: "close" },
                    { label: qsTr("Force Quit"), role: "force-kill", dangerous: true }
                ]
                onPicked: (item) => {
                    shell.close()
                    if (window.id !== undefined) {
                        Compositor.activateControl(window.id, item.role === "zoom" ? "zoom" : item.role)
                    }
                }
            }
        }

        Component {
            id: windowMenu
            MenuPanel {
                originX: shell.openX
                menuWidth: 260
                items: {
                    const rows = []
                    const windows = Compositor.windows
                    for (let i = windows.length - 1; i >= 0; --i) {
                        const window = windows[i]
                        const title = window.title !== "" ? window.title : window.appId
                        rows.push({
                            label: window.minimized ? "— " + title : title,
                            checked: window.focused,
                            role: "activate",
                            id: window.id
                        })
                    }
                    if (rows.length === 0) {
                        rows.push({ label: qsTr("No Windows"), enabled: false })
                    }
                    return rows
                }
                onPicked: (item) => {
                    shell.close()
                    if (item.role === "activate") {
                        Compositor.activateWindow(item.id)
                    }
                }
            }
        }

        Component {
            id: controlCentre
            ControlCentre {
                originX: shell.openX
            }
        }
    }
}
