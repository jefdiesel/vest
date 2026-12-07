// One fact in a details block: a label and its value (plain text; a monospace value such as an
// id wraps anywhere, so it never pushes the page wider). Stacks value below key when narrow.
import QtQuick
import QtQuick.Layouts

GridLayout {
    id: fact
    property Look look: Look {}
    property string key: ""
    property string value: ""
    property bool monospace: false
    property color tone: look.ink
    readonly property bool wide: fact.width >= 360
    Layout.fillWidth: true
    columns: fact.wide ? 2 : 1
    columnSpacing: 16
    rowSpacing: 2
    Text {
        textFormat: Text.PlainText
        text: fact.key
        color: look.dim
        font.family: look.sans
        font.pixelSize: look.px(14)
        Layout.preferredWidth: fact.wide ? look.px(132) : -1
        Layout.fillWidth: !fact.wide
        Layout.alignment: Qt.AlignTop
        wrapMode: Text.Wrap
    }
    Text {
        textFormat: Text.PlainText
        text: fact.value
        color: fact.tone
        font.family: fact.monospace ? look.mono : look.sans
        font.pixelSize: look.px(fact.monospace ? 13 : 14)
        wrapMode: fact.monospace ? Text.WrapAnywhere : Text.Wrap
        Layout.fillWidth: true
    }
}
