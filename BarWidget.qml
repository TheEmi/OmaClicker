pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Autoclicker bar widget. The clicking itself is done by the `autoclick` Rust
// binary (~/.local/bin/autoclick), which publishes its state to
// $XDG_RUNTIME_DIR/autoclick/state.json; every copy of this widget (one per
// monitor) watches that file, so they all agree with each other and with a
// clicker started from a terminal or a keybind.
//
// Left click opens the settings card, right click starts or stops.
BarWidget {
  id: root
  moduleName: "armable.autoclick"
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight
  // The widget is the app: on the bar only between `autoclick open` (the app
  // launcher entry) and Quit. A clicker started from a terminal shows it too.
  visible: root.appOpen || root.running || root.needsSetup

  // ---- settings, kept in this widget's shell.json entry -------------------
  readonly property int intervalMs: clampInt(setting("interval", 100), 1, 600000)
  readonly property int delaySec: clampInt(setting("delay", 3), 0, 600)
  readonly property int clickCount: clampInt(setting("count", 0), 0, 100000000)
  readonly property string mouseButton: ["left", "middle", "right"].indexOf(setting("button", "left")) >= 0
    ? setting("button", "left") : "left"

  function clampInt(v, lo, hi) {
    var n = Math.round(Number(v))
    if (!isFinite(n)) n = lo
    return Math.max(lo, Math.min(hi, n))
  }

  function saveSetting(name, value) {
    var entry = { id: root.moduleName }
    for (const key in root.settings) if (key !== "id") entry[key] = root.settings[key]
    entry[name] = value
    root.settings = entry
    if (root.bar && root.bar.shell && typeof root.bar.shell.updateEntryInline === "function")
      root.bar.shell.updateEntryInline(root.moduleName, entry)
  }

  // ---- clicker state, from the daemon's state file -------------------------
  // Never /tmp: the clicker keeps its lock and state in a directory only you can use.
  readonly property string runtimeDir: Quickshell.env("XDG_RUNTIME_DIR") || ""

  Commons.WatchedFile { id: stateFile; path: root.runtimeDir !== "" ? root.runtimeDir + "/autoclick/state.json" : "" }

  Commons.WatchedFile { id: appFile; path: root.runtimeDir !== "" ? root.runtimeDir + "/autoclick/app.json" : "" }
  readonly property bool appOpen: {
    try { return JSON.parse(appFile.text || "{}").open === true } catch (e) { return false }
  }
  onAppOpenChanged: if (!appOpen) popupOpen = false

  readonly property var clicker: {
    try {
      const o = JSON.parse(stateFile.text || "{}")
      return (o && typeof o === "object") ? o : ({})
    } catch (e) {
      return ({})
    }
  }
  readonly property bool running: clicker.running === true
  readonly property string phase: clicker.phase === "waiting" || clicker.phase === "clicking" ? clicker.phase : "idle"
  readonly property int clicks: clampInt(clicker.clicks || 0, 0, Number.MAX_SAFE_INTEGER)
  readonly property string errorText: typeof clicker.error === "string" ? clicker.error.slice(0, 200) : ""

  // ---- install state: is ~/.local/bin/autoclick built from this version? ----
  // `omarchy plugin add` (and `update`) only fetch this folder; the clicker is
  // built by install.sh, which the card's Finish install / Update button runs.
  readonly property string pluginDir: decodeURIComponent(Qt.resolvedUrl(".").toString().replace(/^file:\/\//, "")).replace(/\/$/, "")
  Commons.WatchedFile { id: manifestFile; path: root.pluginDir + "/manifest.json" }
  readonly property string manifestVersion: {
    try { return String(JSON.parse(manifestFile.text || "{}").version || "") } catch (e) { return "" }
  }
  property string installedVersion: ""
  property bool setupChecked: false
  readonly property bool needsSetup: setupChecked && manifestVersion !== "" && installedVersion !== manifestVersion
  readonly property bool isUpdate: installedVersion !== ""

  Process {
    id: versionProc
    command: ["env", "-u", "MALLOC_CONF", "bash", "-lc", "exec autoclick --version"]
    running: true
    stdout: StdioCollector {
      onStreamFinished: {
        var m = text.match(/^autoclick (\S+)/)
        root.installedVersion = m ? m[1].slice(0, 32) : ""
        root.setupChecked = true
      }
    }
  }

  function recheck() {
    if (!versionProc.running) versionProc.running = true
    if (!statusProc.running) statusProc.running = true
    if (!hotkeyReadProc.running) hotkeyReadProc.running = true
    redrawLauncherIcon()
  }

  function finishInstall() {
    root.popupOpen = false
    var script = root.pluginDir + "/install.sh"
    Util.execArgv(["omarchy-launch-floating-terminal-with-presentation",
      "bash '" + script.replace(/'/g, "'\\''") + "'"])
  }

  // ---- actions --------------------------------------------------------------
  function startClicking() {
    root.popupOpen = false
    Util.execArgv(["autoclick", "start",
      "--interval", String(root.intervalMs),
      "--button", root.mouseButton,
      "--delay", String(root.delaySec * 1000),
      "--count", String(root.clickCount)])
  }
  function stopClicking() { Util.execArgv(["autoclick", "stop"]) }
  function toggle() {
    if (root.running) stopClicking()
    else if (root.appOpen) startClicking()
  }
  function quitApp() {
    root.popupOpen = false
    Util.execArgv(["autoclick", "quit"])
  }

  property bool popupOpen: false
  function close() { popupOpen = false }

  // Clears a state file left behind by a clicker that was killed outright,
  // and creates the file so the watcher has something to watch.
  Process {
    id: statusProc
    command: ["env", "-u", "MALLOC_CONF", "bash", "-lc", "exec autoclick status"]
    running: true
    onExited: { stateFile.reread(); appFile.reread() }
  }

  // ---- hotkey, kept by `autoclick bind` in ~/.config/hypr/autoclick.lua ----
  property string hotkey: ""
  property string hotkeyMessage: ""
  property bool hotkeyFailed: false
  // A combo that's taken is only replaced after Enter a second time.
  property string pendingHotkey: ""
  function normalizeHotkey(c) { return String(c).toUpperCase().replace(/[\s+]+/g, "+") }

  Process {
    id: hotkeyReadProc
    command: ["env", "-u", "MALLOC_CONF", "bash", "-lc", "exec autoclick bind"]
    running: true
    stdout: StdioCollector {
      onStreamFinished: {
        var v = text.trim().slice(0, 64)
        root.hotkey = v === "none" ? "" : v
      }
    }
  }

  function setHotkey(combo) {
    if (hotkeyWriteProc.running) return
    root.hotkeyMessage = ""
    const c = String(combo).trim() === "" ? "none" : String(combo).slice(0, 64)
    const confirmed = root.pendingHotkey !== "" && root.normalizeHotkey(c) === root.pendingHotkey
    root.pendingHotkey = ""
    hotkeyWriteProc.command = ["env", "-u", "MALLOC_CONF", "bash", "-lc", 'exec autoclick bind "$@"', "bash"]
      .concat(confirmed ? ["--force", c] : [c])
    hotkeyWriteProc.running = true
  }

  Process {
    id: hotkeyWriteProc
    stdout: StdioCollector { id: hotkeyOut }
    stderr: StdioCollector { id: hotkeyErr }
    onExited: function(exitCode) {
      var out = hotkeyOut.text.trim().slice(0, 200)
      var err = hotkeyErr.text.trim().replace(/^autoclick: /, "").slice(0, 200)
      root.hotkeyFailed = exitCode !== 0
      const taken = exitCode === 3 ? out.match(/^(.*) \(in use by: (.*)\)$/) : null
      if (taken) {
        root.pendingHotkey = root.normalizeHotkey(taken[1])
        root.hotkeyMessage = strings.t("hotkey.conflict").arg(taken[1]).arg(taken[2])
        return
      }
      if (exitCode !== 0) {
        root.hotkeyMessage = strings.t("hotkey.error").arg(err)
        return
      }
      var m = out.match(/^(.*) \(replaces: (.*)\)$/)
      Qt.callLater(function() { hotkeyField.text = root.hotkey })
      if (out === "hotkey removed") { root.hotkey = ""; root.hotkeyMessage = strings.t("hotkey.removed") }
      else if (m) { root.hotkey = m[1]; root.hotkeyMessage = strings.t("hotkey.replaces").arg(m[1]).arg(m[2]) }
      else { root.hotkey = out; root.hotkeyMessage = strings.t("hotkey.saved").arg(out) }
    }
  }

  // The launcher icon is drawn on the exact pixel grid the Omarchy menu shows
  // it at (Style.font.iconLarge, which follows the text size), so redraw it
  // whenever that size changes. `autoclick icon` leaves an unchanged file alone.
  readonly property int launcherIconPx: Math.round(Style.font.iconLarge * Screen.devicePixelRatio)
  onLauncherIconPxChanged: Qt.callLater(redrawLauncherIcon)
  Component.onCompleted: Qt.callLater(redrawLauncherIcon)
  function redrawLauncherIcon() {
    if (root.launcherIconPx > 0 && !iconProc.running) {
      iconProc.command = ["env", "-u", "MALLOC_CONF", "bash", "-lc", 'exec autoclick icon --size "$1"', "bash", String(root.launcherIconPx)]
      iconProc.running = true
    }
  }
  Process { id: iconProc }

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  Commons.ShellIpc {
    target: "armable.autoclick"
    function toggle(): void { root.toggle() }
    function start(): void { if (!root.running && root.appOpen) root.startClicking() }
    function stop(): void { root.stopClicking() }
    function quit(): void { root.quitApp() }
    function recheck(): void { root.broadcast("recheck") }
    function close(): void { root.popupOpen = false }
    // Called by `autoclick open` right after it marks the app open; the
    // icon has to be laid out on the bar before the card can anchor to it.
    function open(): void {
      appFile.reread()
      Qt.callLater(function() { root.popupOpen = true })
    }
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    // Horizontal bars: one line, icon and count. Vertical (left/right) bars:
    // the same as stacked lines, drawn by the Column below, as the clock does.
    text: root.vertical ? "" : root.labelLines.join(" ")
    labelVisible: !root.vertical
    hasVisualContent: true
    fixedHeight: root.vertical ? root.labelLines.length * Style.bar.iconSlot : -1
    active: root.running
    dimmed: root.needsSetup && !root.running
    tooltipText: root.needsSetup ? strings.t("tooltip.setup")
      : root.running ? strings.t("tooltip.running") : strings.t("tooltip.idle")
    onPressed: function(mouseButton) {
      if (mouseButton === Qt.RightButton && !root.needsSetup) root.toggle()
      else root.popupOpen = !root.popupOpen
    }

    Column {
      visible: root.vertical
      anchors.fill: parent

      Repeater {
        model: root.labelLines

        OpticalGlyph {
          required property string modelData
          required property int index
          width: button.width
          height: Style.bar.iconSlot
          text: modelData
          fontFamily: button.fontFamily
          fontSize: index === 0 ? button.fontSize : root.verticalCountSize
          color: button.active ? button.activeColor : button.foreground
          opacity: button.dimmed ? 0.45 : 1
        }
      }
    }
  }

  // ---- bar label ----------------------------------------------------------
  readonly property string glyph: "󰳽"
  readonly property bool showsCount: root.running && root.phase === "clicking"
  // Full count on a horizontal bar; at most four characters on a vertical one.
  readonly property var labelLines: !showsCount ? [glyph]
    : [glyph, root.vertical ? compactCount(root.clicks) : Commons.I18n.formatNumber(root.clicks)]
  // On a vertical bar the count shares the bar's width with its padding, so it
  // shrinks to fit narrow bars instead of overflowing them.
  readonly property real verticalCountSize: Math.min(button.fontSize, Math.max(6, (root.barSize - Style.space(6)) / 2.3))

  function compactCount(n) {
    if (n < 1000) return Commons.I18n.formatNumber(n)
    if (n < 10000) return Commons.I18n.formatNumber(Math.floor(n / 100) / 10, 1) + "k"
    if (n < 1000000) return Commons.I18n.formatNumber(Math.floor(n / 1000)) + "k"
    return Commons.I18n.formatNumber(Math.floor(n / 1000000)) + "M"
  }

  component Label: Text {
    textFormat: Text.PlainText
    color: Commons.Color.popups.text
    font.family: Style.font.family
    font.pixelSize: Style.font.body
    wrapMode: Text.WordWrap
  }

  // A KeyboardPanel rather than a PopupCard: the bar's popups never get the
  // keyboard, and the hotkey and number fields need typing.
  KeyboardPanel {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    centerOnBar: false
    focusTarget: column
    contentWidth: popup.fittedContentWidth(Style.space(300))
    contentHeight: popup.fittedContentHeight(column.implicitHeight)

    Column {
      id: column
      width: parent.width
      spacing: Style.spacing.xl
      Keys.onEscapePressed: root.close()

      // Header: title and status on the left, Quit in the top right corner.
      Item {
        width: parent.width
        implicitHeight: Math.max(header.implicitHeight, quitButton.implicitHeight)

        Button {
          id: quitButton
          visible: !root.needsSetup
          anchors.top: parent.top
          anchors.right: parent.right
          bordered: true
          foreground: Commons.Color.popups.text
          fontSize: Style.font.bodySmall
          text: strings.t("quit")
          tooltipText: strings.t("quit.tooltip")
          onClicked: root.quitApp()
        }

        Column {
          id: header
          anchors.left: parent.left
          anchors.right: quitButton.visible ? quitButton.left : parent.right
          anchors.rightMargin: Style.spacing.lg
          spacing: Style.spacing.sm

          Label {
            width: parent.width
            text: strings.t("title")
            font.pixelSize: Style.font.subtitle
            font.bold: true
          }
          Label {
            width: parent.width
            opacity: 0.75
            font.pixelSize: Style.font.bodySmall
            text: root.needsSetup ? (root.isUpdate ? strings.t("setup.statusUpdate") : strings.t("setup.status"))
              : root.errorText !== "" ? strings.t("status.error").arg(root.errorText)
              : root.phase === "waiting" ? strings.t("status.waiting")
              : root.phase === "clicking" ? strings.tn("status.clicking", root.clicks).arg(Commons.I18n.formatNumber(root.clicks))
              : root.clicks > 0 ? strings.tn("status.last", root.clicks).arg(Commons.I18n.formatNumber(root.clicks))
              : strings.t("status.idle")
          }
        }
      }

      // Shown until install.sh has built a clicker matching this version.
      Column {
        visible: root.needsSetup
        width: parent.width
        spacing: Style.spacing.xl

        Label {
          width: parent.width
          opacity: 0.75
          font.pixelSize: Style.font.bodySmall
          text: strings.t("setup.body")
        }
        Button {
          width: parent.width
          bordered: true
          foreground: Commons.Color.popups.text
          text: root.isUpdate ? strings.t("setup.update") : strings.t("setup.install")
          onClicked: root.finishInstall()
        }
      }

      Column {
        visible: !root.needsSetup
        width: parent.width
        spacing: Style.spacing.xl

        Column {
          width: parent.width
          spacing: Style.spacing.md

          Label {
            text: strings.t("button")
            opacity: 0.6
            font.pixelSize: Style.font.bodySmall
          }
          ButtonGroup {
            enabled: !root.running
            foreground: Commons.Color.popups.text
            value: root.mouseButton
            options: [
              { value: "left", label: strings.t("button.left") },
              { value: "middle", label: strings.t("button.middle") },
              { value: "right", label: strings.t("button.right") }
            ]
            onChanged: function(value) { root.saveSetting("button", value) }
          }
        }

        Row {
          spacing: Style.spacing.xxl
          enabled: !root.running

          NumberField {
            label: strings.t("interval")
            foreground: Commons.Color.popups.text
            from: 1
            to: 600000
            stepSize: 10
            value: root.intervalMs
            onModified: function(value) { root.saveSetting("interval", value) }
          }
          NumberField {
            label: strings.t("delay")
            foreground: Commons.Color.popups.text
            from: 0
            to: 600
            value: root.delaySec
            onModified: function(value) { root.saveSetting("delay", value) }
          }
        }

        NumberField {
          enabled: !root.running
          label: strings.t("count")
          foreground: Commons.Color.popups.text
          from: 0
          to: 100000000
          stepSize: 10
          value: root.clickCount
          onModified: function(value) { root.saveSetting("count", value) }
        }

        Label {
          width: parent.width
          opacity: 0.6
          font.pixelSize: Style.font.bodySmall
          text: strings.t("cps").arg(Commons.I18n.formatNumber(Math.round(10000 / root.intervalMs) / 10, root.intervalMs > 100 ? 1 : 0))
        }

        Button {
          width: parent.width
          bordered: true
          foreground: Commons.Color.popups.text
          active: root.running
          text: root.running ? strings.t("stop") : strings.t("start")
          onClicked: root.toggle()
        }

        Column {
          width: parent.width
          spacing: Style.spacing.md

          Label {
            text: strings.t("hotkey")
            opacity: 0.6
            font.pixelSize: Style.font.bodySmall
          }
          TextField {
            id: hotkeyField
            width: parent.width
            foreground: Commons.Color.popups.text
            font.family: Style.font.family
            font.pixelSize: Style.font.body
            text: root.hotkey
            placeholderText: strings.t("hotkey.placeholder")
            maximumLength: 64
            enabled: !hotkeyWriteProc.running
            onAccepted: root.setHotkey(text)
          }
          Label {
            width: parent.width
            opacity: root.hotkeyFailed ? 1 : 0.6
            color: root.hotkeyFailed ? Commons.Color.urgent : Commons.Color.popups.text
            font.pixelSize: Style.font.bodySmall
            text: root.hotkeyMessage !== "" ? root.hotkeyMessage
              : hotkeyField.activeFocus ? strings.t("hotkey.help")
              : root.hotkey === "" ? strings.t("hotkey.none")
              : strings.t("hotkey.help")
          }
        }
      }
    }
  }
}
