import XCTest

/// Aviso de versão nova (GLUpdateNotice.m), contra os servidores locais que o workflow ios.yml sobe.
final class UpdateNoticeTests: XCTestCase {
    private func launch(_ port: Int, language: String = "pt-BR", reset: Bool = true) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchEnvironment["GL_APPS_BASE_URL"] = "http://localhost:\(port)"
        app.launchArguments = ["-AppleLanguages", "(\(language))"]
        if reset {
            // Argumentos têm prioridade sobre o que foi gravado: zera o adiamento de um teste anterior.
            app.launchArguments += ["-gl_updater_snooze_version", "nenhuma"]
        }
        app.launch()
        return app
    }

    private func shot(_ name: String) {
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "/tmp/gl-shots/\(name).png"))
    }

    override func setUp() {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
    }

    func testNewVersionAsksOnceAndSnoozes() {
        var app = launch(8099)
        XCTAssertTrue(app.staticTexts["Atualização disponível"].waitForExistence(timeout: 20))
        XCTAssertTrue(app.staticTexts["Sonam 9.9.9 já pode ser baixado."].exists)
        XCTAssertTrue(app.staticTexts["Notas de teste."].exists)
        XCTAssertTrue(app.buttons["Baixar"].isHittable)
        shot("retrato")
        app.buttons["Agora não"].tap()
        XCTAssertFalse(app.staticTexts["Atualização disponível"].waitForExistence(timeout: 2))

        app.terminate()
        app = launch(8099, reset: false)
        XCTAssertFalse(app.staticTexts["Atualização disponível"].waitForExistence(timeout: 8), "adiado por 24 h")
    }

    func testLandscapeKeepsButtonsVisible() {
        XCUIDevice.shared.orientation = .landscapeLeft
        let app = launch(8099, language: "en")
        XCTAssertTrue(app.staticTexts["Update available"].waitForExistence(timeout: 20))
        XCTAssertTrue(app.buttons["Download"].isHittable)
        XCTAssertTrue(app.buttons["Not now"].isHittable)
        shot("deitado")
    }

    func testSameVersionStaysQuiet() {
        let app = launch(8098)
        XCTAssertFalse(app.staticTexts["Atualização disponível"].waitForExistence(timeout: 8))
    }
}
