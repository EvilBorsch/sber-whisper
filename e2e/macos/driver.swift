// Проверяет диктовку так, как её видит пользователь: ищет окна приложения на экране, нажимает настоящие клавиши
// и кнопку мыши, а результат читает из поля чужого приложения через Accessibility.
//   driver <pid Sber Whisper> <pid приложения с полем> <chrome|textedit|vscode> <сочетание: f19|cmd+g> [файл] [речь для динамиков]
import AppKit
import ApplicationServices

let arguments = CommandLine.arguments
let whisperPid = pid_t(arguments[1])!
let targetPid = pid_t(arguments[2])!
let target = arguments[3]
let hotkey = arguments[4]
let documentPath = arguments.count > 5 ? arguments[5] : ""
let speech = arguments.count > 6 ? arguments[6] : ""

let speechSeconds = 3.6
let expectedWords = ["проверка", "диктовки"]
let idle = CGSize(width: 32, height: 32)
let recording = CGSize(width: 124, height: 32)
let popup = CGSize(width: 440, height: 92)
var failures = 0

func check(_ name: String, _ passed: Bool, _ detail: String = "") {
    print("\(passed ? "OK  " : "FAIL") [\(target)] \(name)\(detail.isEmpty ? "" : ": \(detail)")")
    if !passed { failures += 1 }
}

func whisperWindows() -> [CGRect] {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    return list.filter { $0[kCGWindowOwnerPID as String] as? pid_t == whisperPid }
        .compactMap { CGRect(dictionaryRepresentation: $0[kCGWindowBounds as String] as! CFDictionary) }
}

func window(_ size: CGSize) -> CGRect? { whisperWindows().first { $0.size == size } }

@discardableResult
func wait(_ seconds: Double, until condition: () -> Bool) -> Bool {
    let deadline = Date().addingTimeInterval(seconds)
    while Date() < deadline {
        if condition() { return true }
        usleep(30_000)
    }
    return condition()
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

let targetApp = AXUIElementCreateApplication(targetPid)

func focusedField() -> AXUIElement? {
    attribute(targetApp, kAXFocusedUIElementAttribute).map { $0 as! AXUIElement }
}

func fieldFrame() -> CGRect? {
    guard let field = focusedField(), let position = attribute(field, kAXPositionAttribute),
        let size = attribute(field, kAXSizeAttribute)
    else { return nil }
    var frame = CGRect.zero
    AXValueGetValue(position as! AXValue, .cgPoint, &frame.origin)
    AXValueGetValue(size as! AXValue, .cgSize, &frame.size)
    return frame
}

func windowTitle() -> String {
    attribute(targetApp, kAXFocusedWindowAttribute)
        .flatMap { attribute($0 as! AXUIElement, kAXTitleAttribute) as? String } ?? ""
}

func targetIsFrontmost() -> Bool {
    // NSWorkspace обновляется только через run loop, поэтому спрашиваем систему напрямую.
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
    let front = (list as! [[String: Any]]).first {
        $0[kCGWindowLayer as String] as? Int == 0
    }
    return front?[kCGWindowOwnerPID as String] as? pid_t == targetPid
}

// Нажатия уходят тому, кто впереди: если пользователь переключил окно, останавливаемся, а не печатаем ему в чат.
func requireTarget() {
    if !targetIsFrontmost() {
        print("STOP [\(target)] впереди другое приложение, ввод прекращён")
        exit(2)
    }
}

func press(_ key: CGKeyCode, _ flags: CGEventFlags = []) {
    requireTarget()
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: down)!
        event.flags = flags
        event.post(tap: .cghidEventTap)
        usleep(20_000)
    }
}

func pressHotkey() {
    if hotkey == "f19" { press(80) } else { press(5, .maskCommand) }
}

func click(_ point: CGPoint) {
    requireTarget()
    let previous = CGEvent(source: nil)!.location
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)!
            .post(tap: .cghidEventTap)
        usleep(60_000)
    }
    CGWarpMouseCursorPosition(previous)
}

func text() -> String {
    if target == "vscode" {
        // Редактор VS Code не отдаёт весь текст через Accessibility, поэтому сохраняем файл и читаем его.
        press(1, .maskCommand)
        usleep(500_000)
        return (try? String(contentsOfFile: documentPath, encoding: .utf8)) ?? ""
    }
    return focusedField().flatMap { attribute($0, kAXValueAttribute) as? String } ?? ""
}

func dictations() -> Int {
    let normalized = text().lowercased()
    return expectedWords.map { normalized.components(separatedBy: $0).count - 1 }.min()!
}

func speak() {
    if !speech.isEmpty {
        let player = Process()
        player.executableURL = URL(fileURLWithPath: "/usr/bin/afplay")
        player.arguments = [speech]
        try! player.run()
    }
    usleep(useconds_t(speechSeconds * 1_000_000))
}

guard AXIsProcessTrusted() else {
    print("STOP Терминалу нужен Универсальный доступ: Системные настройки → Конфиденциальность и безопасность")
    exit(2)
}
NSRunningApplication(processIdentifier: targetPid)?.activate()
wait(5, until: targetIsFrontmost)

// 1. Кнопка сама появляется у края поля.
let appeared = wait(12) { window(idle) != nil }
check("кнопка появилась у поля", appeared)
guard appeared, let button = window(idle) else { exit(1) }
if target != "vscode", let field = fieldFrame() {
    let gap = field.maxX - button.maxX
    check("кнопка внутри поля у правого края", field.contains(button) && gap >= 0 && gap <= 40, "до края \(Int(gap)) px")
}

// 2. Первый же клик начинает запись и не отнимает фокус.
click(CGPoint(x: button.midX, y: button.midY))
check("первый клик начал запись", wait(2) { window(recording) != nil })
check("фокус остался в поле", targetIsFrontmost() && focusedField() != nil)
check("плашка снизу не мешает", window(popup) == nil)
if let active = window(recording) {
    check("кнопка стоит на месте и выросла влево", abs(active.maxX - button.maxX) <= 1 && active.midY == button.midY)
}
speak()

// 3. Второй клик завершает диктовку, текст появляется в поле.
click(CGPoint(x: button.midX, y: button.midY))
let inserted = wait(25) { dictations() == 1 }
check("текст вставлен кликом", inserted, text())

// 4. Пока печатают, кнопки нет.
sleep(2)
check("после вставки кнопка вернулась", wait(3) { window(idle) != nil })
press(49)
check("на время печати кнопка исчезла", wait(0.6) { window(idle) == nil })
check("после паузы в печати вернулась", wait(3) { window(idle) != nil })

// 5. Esc отменяет диктовку с клавиатуры, ничего не вставляя.
let beforeCancel = text()
wait(3) { window(idle) != nil }
pressHotkey()
check("сочетание клавиш открыло плашку", wait(2) { window(popup) != nil })
check("кнопка у поля скрыта на время диктовки", wait(1) { window(idle) == nil })
usleep(1_200_000)
press(53)
check("Esc закрыл плашку", wait(2) { window(popup) == nil })
sleep(2)
check("после отмены ничего не вставлено", text() == beforeCancel)
if target == "chrome" {
    check("Esc отмены не дошёл до страницы", windowTitle().hasPrefix("Esc: 0"), windowTitle())
    press(53)
    check("без диктовки Esc работает как обычно", wait(2) { windowTitle().hasPrefix("Esc: 1") }, windowTitle())
}

// 6. Полная диктовка с клавиатуры.
pressHotkey()
check("запись с клавиатуры началась", wait(2) { window(popup) != nil })
speak()
pressHotkey()
check("текст вставлен сочетанием клавиш", wait(25) { dictations() == 2 }, text())
check("плашка закрылась сама", wait(4) { window(popup) == nil })

print(failures == 0 ? "PASSED [\(target)]" : "FAILED [\(target)]: \(failures)")
exit(failures == 0 ? 0 : 1)
