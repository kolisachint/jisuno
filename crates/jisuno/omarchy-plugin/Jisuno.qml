import QtQuick
import QtQuick.Shapes
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// The Jisuno bar item. Jisuno writes this file; edits are lost at its next start.
//
// Left click opens the panel, right click the menu. Everything shown comes
// from Jisuno: its state from status.json, which it rewrites on every change,
// and the last dictations from `jisuno ctl recent`, because dictated text is
// never written to a file.
Panel {
  id: root
  moduleName: "jisuno"
  ipcTarget: "jisuno"

  readonly property string program: "@JISUNO@"

  readonly property color foreground: bar ? bar.foreground : Commons.Color.foreground
  readonly property color dim: Qt.darker(foreground, 1.4)
  readonly property bool darkPanel: Commons.Color.popups.background.hslLightness < 0.5
  readonly property bool darkBar: barForeground.hslLightness > 0.5

  readonly property var status: {
    try {
      return JSON.parse(statusFile.text)
    } catch (e) {
      return null
    }
  }
  readonly property bool running: status !== null && !crashed
  readonly property string iconState: running ? status.state : "off"
  readonly property var need: running ? status.need : null

  property bool crashed: false
  property bool menuMode: false
  property var recent: []
  property int copied: -1
  property string cursor: ""

  // What Up, Down and Enter walk through, from top to bottom.
  readonly property var stops: {
    if (!running) return ["start"]
    var stops = []
    if (menuMode) {
      if (canSwitchModel) stops.push("model")
      return stops.concat(["settings", "quit"])
    }
    if (need && need.button) stops.push("fix")
    for (var i = 0; i < recent.length; i++) stops.push("recent" + i)
    if (canSwitchModel) stops.push("model")
    return stops.concat(["settings", "quit"])
  }
  readonly property bool canSwitchModel: running && status.model_present && status.state !== "working" && status.state !== "listening"
  readonly property string modelAction: running && status.model_loaded ? "Unload model" : "Load model now"

  function tell(args) {
    Quickshell.execDetached([program, "ctl"].concat(args))
  }

  function activate(stop) {
    if (stop === "start") Quickshell.execDetached([program, "app"])
    else if (stop === "fix") tell(["fix", need.fix])
    else if (stop === "model") tell([status.model_loaded ? "unload" : "warm"])
    else if (stop === "settings" || stop === "quit") tell([stop])
    else if (stop.startsWith("recent")) {
      copied = Number(stop.slice(6))
      tell(["copy", String(copied)])
      copiedTimer.restart()
      return
    }
    // The panel stays to show what a fix or the model button changes.
    if (menuMode || stop === "settings" || stop === "quit") close()
  }

  function moveCursor(by) {
    var at = stops.indexOf(cursor)
    cursor = stops[at < 0 ? (by > 0 ? 0 : stops.length - 1) : (at + by + stops.length) % stops.length]
  }

  function press(mouseButton) {
    var menu = mouseButton === Qt.RightButton
    if (opened && menuMode === menu) {
      close()
      return
    }
    menuMode = menu
    cursor = ""
    open()
  }

  function refreshRecent() {
    if (running && opened && !menuMode) recentProcess.running = true
    else if (!running) recent = []
  }

  onOpenedChanged: {
    if (!opened) return
    copied = -1
    refreshRecent()
    Qt.callLater(function() { if (panel.loadedContent) panel.loadedContent.forceActiveFocus() })
  }
  onStatusChanged: refreshRecent()
  onRunningChanged: refreshRecent()

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  Commons.WatchedFile {
    id: statusFile
    path: (Quickshell.env("XDG_RUNTIME_DIR") || Quickshell.env("HOME") + "/.local/state") + "/jisuno/status.json"
  }

  // The watch covers every change while Jisuno runs. This covers the rest: its
  // folder is new after each login, and a crash leaves the file behind.
  FileView {
    id: processName
    path: root.status && root.status.pid ? "/proc/" + root.status.pid + "/comm" : ""
    printErrors: false
    blockAllReads: true
  }
  Timer {
    interval: 5000
    running: true
    repeat: true
    onTriggered: {
      if (root.status === null) {
        statusFile.reread()
        return
      }
      processName.reload()
      root.crashed = !processName.text().startsWith("jisuno")
      if (root.crashed) statusFile.reread()
    }
  }

  Process {
    id: recentProcess
    command: [root.program, "ctl", "recent"]
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: {
        try {
          root.recent = JSON.parse(text)
        } catch (e) {
          root.recent = []
        }
      }
    }
  }

  Timer {
    id: copiedTimer
    interval: 1500
    onTriggered: root.copied = -1
  }

  // The five-bar wave of Jisuno, on its 16 px grid.
  component Wave: Shape {
    id: wave
    property color color: root.foreground
    property real stroke: 1.6
    width: 16
    height: 16
    preferredRendererType: Shape.CurveRenderer

    ShapePath {
      strokeColor: wave.color
      strokeWidth: wave.stroke
      fillColor: "transparent"
      capStyle: ShapePath.RoundCap
      PathSvg { path: "M2 6.5V9.5M5 4V12M8 2V14M11 4.5V11.5M14 6.5V9.5" }
    }
  }

  component StateIcon: Item {
    width: 16
    height: 16

    // Every state fills the same square, so the icon never changes size.
    Rectangle {
      anchors.fill: parent
      color: "transparent"
    }

    Wave {
      visible: root.iconState === "ready" || root.iconState === "unloaded" || root.iconState === "off"
      color: root.barForeground
      opacity: root.iconState === "off" ? 0.35 : (root.iconState === "unloaded" || root.need ? 0.6 : 1)
    }

    Rectangle {
      visible: root.iconState === "listening"
      anchors.fill: parent
      radius: width / 2
      color: root.darkBar ? "#a78bfa" : "#7c3aed"
      antialiasing: true

      Wave {
        anchors.centerIn: parent
        scale: 0.62
        stroke: 2
        color: root.darkBar ? "#1b1630" : "#ffffff"
      }
    }

    Item {
      visible: root.iconState === "working"
      anchors.fill: parent
      readonly property color ring: root.darkBar ? "#60a5fa" : "#2563eb"

      Rectangle {
        anchors.fill: parent
        radius: width / 2
        color: "transparent"
        border.width: 2
        border.color: Qt.alpha(parent.ring, 0.3)
        antialiasing: true
      }
      Shape {
        width: 16
        height: 16
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
          strokeColor: root.darkBar ? "#60a5fa" : "#2563eb"
          strokeWidth: 2
          fillColor: "transparent"
          capStyle: ShapePath.RoundCap
          PathAngleArc {
            centerX: 8
            centerY: 8
            radiusX: 7
            radiusY: 7
            startAngle: -90
            sweepAngle: 90
          }
        }
        RotationAnimation on rotation {
          from: 0
          to: 360
          duration: 1000
          loops: Animation.Infinite
          running: root.iconState === "working" && !Style.reduceMotion
        }
      }
    }

    Rectangle {
      visible: root.running && (root.need !== null || root.status.class.indexOf("paused") >= 0)
      x: 10
      y: 10
      width: 6
      height: 6
      radius: 3
      color: root.need ? "#f59e0b" : "#dc2626"
      antialiasing: true
    }
  }

  component BodyText: Text {
    textFormat: Text.PlainText
    color: root.foreground
    font.family: Style.font.family
    font.pixelSize: Style.font.body
  }

  component StopButton: Button {
    required property string stop
    bordered: true
    hasCursor: root.cursor === stop
    onHovered: function(on) { root.cursor = on ? stop : "" }
    onClicked: root.activate(stop)
  }

  component MenuRow: PopupMenuRow {
    required property string stop
    highlighted: root.cursor === stop
    onTriggered: root.activate(stop)
  }

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    tooltipText: root.running ? root.status.tooltip : "Jisuno, not running"
    iconComponent: Component { StateIcon {} }
    onPressed: function(mouseButton) { root.press(mouseButton) }
  }

  KeyboardPanel {
    id: panel
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: panel.loadedContent
    contentWidth: panel.fittedContentWidth(Style.space(root.menuMode ? 200 : 340))
    contentHeight: panel.fittedContentHeight(panel.loadedContentHeight)

    content: PanelKeyCatcher {
      implicitHeight: root.menuMode ? menuColumn.implicitHeight : panelColumn.implicitHeight
      anchors.fill: parent
      onMoveRequested: function(dx, dy) { root.moveCursor(dx + dy) }
      onActivateRequested: if (root.stops.indexOf(root.cursor) >= 0) root.activate(root.cursor)
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }

      Column {
        id: menuColumn
        visible: root.menuMode
        width: parent.width
        spacing: Style.space(4)

        BodyText {
          width: parent.width
          leftPadding: Style.spacing.controlPaddingX
          bottomPadding: Style.space(4)
          text: root.running ? root.status.headline : "Not running"
          color: root.dim
          font.pixelSize: Style.font.bodySmall
          elide: Text.ElideRight
        }
        MenuRow {
          stop: "start"
          visible: !root.running
          text: "Start Jisuno"
        }
        MenuRow {
          stop: "model"
          visible: root.canSwitchModel
          text: root.modelAction
        }
        MenuRow {
          stop: "settings"
          visible: root.running
          text: "Settings…"
        }
        PanelSeparator { visible: root.running }
        MenuRow {
          stop: "quit"
          visible: root.running
          text: "Quit Jisuno"
        }
      }

      Column {
        id: panelColumn
        visible: !root.menuMode
        width: parent.width
        spacing: Style.space(12)

        PanelHero {
          title: "Jisuno"
          detail: root.running ? root.status.headline : ""
          meta: root.running ? root.status.detail : "Not running"
          foreground: root.foreground
          iconComponent: Component {
            Item {
              implicitWidth: Style.font.display
              implicitHeight: Style.font.display
              Wave {
                anchors.centerIn: parent
                scale: Style.font.display / 16
              }
            }
          }
        }

        Column {
          visible: root.need !== null
          width: parent.width
          spacing: Style.space(8)

          PanelSeparator {}
          BodyText {
            width: parent.width
            text: root.need ? root.need.title : ""
            color: root.darkPanel ? "#f59e0b" : "#b45309"
            font.bold: true
            wrapMode: Text.WordWrap
          }
          BodyText {
            width: parent.width
            visible: text !== ""
            text: root.need ? root.need.text : ""
            wrapMode: Text.WordWrap
          }
          StopButton {
            stop: "fix"
            visible: text !== ""
            text: root.need ? root.need.button : ""
          }
        }

        BodyText {
          visible: root.running && root.need === null
          width: parent.width
          text: root.running && root.status.key ? "Hold " + root.status.key + " and speak. Let go to insert." : "Set a dictation key in Settings."
          wrapMode: Text.WordWrap
        }

        Column {
          visible: root.running
          width: parent.width
          spacing: Style.space(6)

          PanelSeparator {}
          PanelSectionHeader { text: "Recent, kept in memory only" }
          BodyText {
            visible: root.recent.length === 0
            width: parent.width
            text: "Your last five dictations show here until you quit."
            color: root.dim
            wrapMode: Text.WordWrap
          }
          Repeater {
            model: root.recent
            CursorSurface {
              id: line
              required property var modelData
              required property int index
              readonly property string stop: "recent" + index
              width: parent.width
              implicitHeight: words.implicitHeight + Style.space(10)
              hasCursor: root.cursor === stop

              BodyText {
                id: words
                anchors.verticalCenter: parent.verticalCenter
                anchors.left: parent.left
                anchors.leftMargin: Style.space(8)
                anchors.right: note.left
                anchors.rightMargin: Style.space(8)
                textFormat: Text.StyledText
                text: root.markedWords(line.modelData.words)
                elide: Text.ElideRight
                maximumLineCount: 1
              }
              BodyText {
                id: note
                anchors.verticalCenter: parent.verticalCenter
                anchors.right: parent.right
                anchors.rightMargin: Style.space(8)
                text: root.copied === line.index ? "Copied" : (line.modelData.not_inserted ? "not inserted" : (line.hasCursor ? "copy" : ""))
                color: root.dim
                font.pixelSize: Style.font.caption
              }
              MouseArea {
                id: lineMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onEntered: root.cursor = line.stop
                onClicked: root.activate(line.stop)
              }
            }
          }
        }

        PanelSeparator {}

        Row {
          spacing: Style.space(8)

          StopButton {
            stop: "start"
            visible: !root.running
            text: "Start Jisuno"
          }
          StopButton {
            stop: "model"
            visible: root.canSwitchModel
            text: root.modelAction
          }
          StopButton {
            stop: "settings"
            visible: root.running
            text: "Settings"
          }
          StopButton {
            stop: "quit"
            visible: root.running
            text: "Quit"
          }
        }
      }
    }
  }

  // White, yellow, red: how sure the model was. Red is underlined as well, so
  // the marks do not rest on colour alone.
  function markedWords(words) {
    var unsure = darkPanel ? "#fbbf24" : "#a16207"
    var veryUnsure = darkPanel ? "#f87171" : "#dc2626"
    return words.map(function(word) {
      var text = word.text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
      if (word.level === "unsure") return "<font color=\"" + unsure + "\">" + text + "</font>"
      if (word.level === "very-unsure") return "<u><font color=\"" + veryUnsure + "\">" + text + "</font></u>"
      return text
    }).join(" ")
  }
}
