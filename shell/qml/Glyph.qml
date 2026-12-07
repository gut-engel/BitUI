// One status icon, drawn rather than themed.
//
// The shell draws its own icons for the same reason the compositor draws its
// own pointer: an icon theme is a dependency on whatever the distribution
// happened to install, and a menu bar with one missing icon in it looks
// broken in a way nothing else does. These are stroked paths in a 24x24 box,
// scaled to whatever size the bar asks for, so they stay crisp at any scale.
import QtQuick
import QtQuick.Shapes

Item {
    id: root

    property string name: ""
    property color color: "black"
    property real thickness: 1.7
    // Dims the whole icon without changing its colour, for a module whose
    // reading is off rather than absent.
    property real dim: 1.0

    implicitWidth: 16
    implicitHeight: 16
    opacity: dim

    readonly property var icons: ({
        "wifi": {
            strokes: [
                "M2.6 9.1 A 13.2 13.2 0 0 1 21.4 9.1",
                "M6.3 12.7 A 8.3 8.3 0 0 1 17.7 12.7",
                "M9.8 16.2 A 3.9 3.9 0 0 1 14.2 16.2"
            ],
            fills: ["M12 18.3 a1.6 1.6 0 1 0 0.01 0 z"]
        },
        "wifi-off": {
            strokes: [
                "M9.8 16.2 A 3.9 3.9 0 0 1 14.2 16.2",
                "M4 4 L20 20"
            ],
            fills: ["M12 18.3 a1.6 1.6 0 1 0 0.01 0 z"]
        },
        "bluetooth": {
            strokes: [
                "M12 3 L12 21",
                "M12 12 L17.5 7.6 L12 3",
                "M12 12 L17.5 16.4 L12 21",
                "M6.8 8.6 L12 12",
                "M6.8 15.4 L12 12"
            ],
            fills: []
        },
        "moon": {
            strokes: [],
            fills: ["M15.6 3.1 a9 9 0 1 0 5.2 11.7 A7.4 7.4 0 0 1 15.6 3.1 z"]
        },
        "speaker": {
            strokes: [
                "M15.4 9.3 a4.1 4.1 0 0 1 0 5.4",
                "M18 6.8 a7.7 7.7 0 0 1 0 10.4"
            ],
            fills: ["M3.6 9.4 h3.3 L11.6 5.1 v13.8 L6.9 14.6 H3.6 z"]
        },
        "speaker-muted": {
            strokes: [
                "M15.4 9.8 L20.2 14.6",
                "M20.2 9.8 L15.4 14.6"
            ],
            fills: ["M3.6 9.4 h3.3 L11.6 5.1 v13.8 L6.9 14.6 H3.6 z"]
        },
        "sun": {
            strokes: [
                "M12 1.8 L12 4.4", "M12 19.6 L12 22.2",
                "M1.8 12 L4.4 12", "M19.6 12 L22.2 12",
                "M4.8 4.8 L6.7 6.7", "M17.3 17.3 L19.2 19.2",
                "M19.2 4.8 L17.3 6.7", "M6.7 17.3 L4.8 19.2"
            ],
            fills: ["M12 7.6 a4.4 4.4 0 1 0 0.01 0 z"]
        },
        "check": { strokes: ["M5 12.6 L9.6 17.2 L19 6.8"], fills: [] },
        "chevron": { strokes: ["M7.2 10 L12 14.8 L16.8 10"], fills: [] },
        "power": { strokes: ["M12 2.8 L12 11", "M6.2 6.4 a8 8 0 1 0 11.6 0"], fills: [] },
        "bolt": { strokes: [], fills: ["M13.4 2 L5.6 13.2 h5 L9.2 22 L17.4 10.4 h-5.2 z"] }
    })

    readonly property var icon: icons[name] !== undefined ? icons[name] : { strokes: [], fills: [] }

    Shape {
        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer
        // Everything is authored in a 24x24 box and scaled here, so one icon
        // cannot drift from the rest by being drawn at its final size.
        transform: Scale {
            xScale: root.width / 24
            yScale: root.height / 24
        }

        // Fixed slots rather than a Repeater: a Shape's children are paths,
        // not items, and a Repeater can only produce items. An icon with
        // fewer strokes than slots leaves the rest transparent, which costs
        // nothing to draw.
        ShapePath {
            id: s0
            readonly property string stroke: root.icon.strokes.length > 0 ? root.icon.strokes[0] : ""
            strokeColor: stroke === "" ? "transparent" : root.color
            strokeWidth: root.thickness
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: parent.stroke === "" ? "M0 0" : parent.stroke }
        }

        ShapePath {
            id: s1
            readonly property string stroke: root.icon.strokes.length > 1 ? root.icon.strokes[1] : ""
            strokeColor: stroke === "" ? "transparent" : root.color
            strokeWidth: root.thickness
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: parent.stroke === "" ? "M0 0" : parent.stroke }
        }

        ShapePath {
            id: s2
            readonly property string stroke: root.icon.strokes.length > 2 ? root.icon.strokes[2] : ""
            strokeColor: stroke === "" ? "transparent" : root.color
            strokeWidth: root.thickness
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: parent.stroke === "" ? "M0 0" : parent.stroke }
        }

        ShapePath {
            id: s3
            readonly property string stroke: root.icon.strokes.length > 3 ? root.icon.strokes[3] : ""
            strokeColor: stroke === "" ? "transparent" : root.color
            strokeWidth: root.thickness
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: parent.stroke === "" ? "M0 0" : parent.stroke }
        }

        ShapePath {
            id: s4
            readonly property string stroke: root.icon.strokes.length > 4 ? root.icon.strokes[4] : ""
            strokeColor: stroke === "" ? "transparent" : root.color
            strokeWidth: root.thickness
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: parent.stroke === "" ? "M0 0" : parent.stroke }
        }

        ShapePath {
            id: s5
            readonly property string stroke: root.icon.strokes.length > 5 ? root.icon.strokes[5] : ""
            strokeColor: stroke === "" ? "transparent" : root.color
            strokeWidth: root.thickness
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: parent.stroke === "" ? "M0 0" : parent.stroke }
        }

        ShapePath {
            id: s6
            readonly property string stroke: root.icon.strokes.length > 6 ? root.icon.strokes[6] : ""
            strokeColor: stroke === "" ? "transparent" : root.color
            strokeWidth: root.thickness
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: parent.stroke === "" ? "M0 0" : parent.stroke }
        }

        ShapePath {
            id: s7
            readonly property string stroke: root.icon.strokes.length > 7 ? root.icon.strokes[7] : ""
            strokeColor: stroke === "" ? "transparent" : root.color
            strokeWidth: root.thickness
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: s7.stroke === "" ? "M0 0" : s7.stroke }
        }

        ShapePath {
            id: fill0
            readonly property string shape: root.icon.fills.length > 0 ? root.icon.fills[0] : ""
            strokeColor: "transparent"
            fillColor: shape === "" ? "transparent" : root.color
            PathSvg { path: fill0.shape === "" ? "M0 0" : fill0.shape }
        }
    }
}
