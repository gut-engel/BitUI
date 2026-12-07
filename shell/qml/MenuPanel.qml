// A menu: a popover full of rows, built from a model of plain objects.
//
//     { label: "Zoom", shortcut: "Super+Up", role: "zoom" }
//     { separator: true }
//
// The bar's own menus are described this way rather than built out of
// components, because the next thing to fill a menu is an application's
// `com.canonical.dbusmenu` (ROADMAP M3), which arrives as data too.
import QtQuick

Popover {
    id: root

    property var items: []
    property int menuWidth: 210

    signal picked(var item)

    width: menuWidth
    height: column.height + 10

    Column {
        id: column
        y: 5
        width: parent.width

        Repeater {
            model: root.items

            Item {
                width: column.width
                height: modelData.separator ? 9 : row.implicitHeight

                Rectangle {
                    visible: modelData.separator === true
                    anchors.centerIn: parent
                    width: parent.width - 20
                    height: 1
                    color: Theme.hairline
                }

                MenuRow {
                    id: row
                    visible: modelData.separator !== true
                    width: parent.width
                    label: modelData.label !== undefined ? modelData.label : ""
                    shortcut: modelData.shortcut !== undefined ? modelData.shortcut : ""
                    enabled: modelData.enabled !== false
                    checked: modelData.checked === true
                    dangerous: modelData.dangerous === true
                    onActivated: root.picked(modelData)
                }
            }
        }
    }
}
