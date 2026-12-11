import AVFoundation
import Speech

private enum DictationError: LocalizedError {
    case microphone, recording, language, model

    var errorDescription: String? {
        switch self {
        case .microphone:
            return "Allow Comarchy in System Settings → Privacy & Security → Microphone, then try again."
        case .recording:
            return "Couldn’t record audio. Check your microphone and try again."
        case .language:
            return "Dictation is unavailable for your language. Check your Mac’s preferred language."
        case .model:
            return "Couldn’t load the speech model. Check your connection and try again."
        }
    }
}

@available(macOS 26.0, *)
@MainActor
private final class Dictation {
    static var active: Dictation?

    let token: String
    let file = FileManager.default.temporaryDirectory
        .appendingPathComponent(UUID().uuidString).appendingPathExtension("caf")
    var recorder: AVAudioRecorder?
    var model: Task<SpeechTranscriber, Error>?
    var analyzer: SpeechAnalyzer?

    init(token: String) {
        self.token = token
    }

    func start() async throws {
        guard await microphoneAccess() else { throw DictationError.microphone }
        guard Self.active === self else { throw CancellationError() }

        do {
            let recorder = try AVAudioRecorder(url: file, settings: [
                AVFormatIDKey: kAudioFormatLinearPCM,
                AVSampleRateKey: 48_000,
                AVNumberOfChannelsKey: 1,
                AVLinearPCMBitDepthKey: 16,
            ])
            guard recorder.record() else { throw DictationError.recording }
            self.recorder = recorder
        } catch {
            throw DictationError.recording
        }

        model = Task { try await Self.loadModel() }
    }

    static func loadModel() async throws -> SpeechTranscriber {
        guard let locale = await SpeechTranscriber.supportedLocale(equivalentTo: .current) else {
            throw DictationError.language
        }
        let transcriber = SpeechTranscriber(locale: locale, preset: .transcription)
        do {
            if let request = try await AssetInventory.assetInstallationRequest(supporting: [transcriber]) {
                try await request.downloadAndInstall()
            }
        } catch {
            throw DictationError.model
        }
        return transcriber
    }

    func stop() async throws -> String {
        guard let recorder, let model else { throw DictationError.recording }
        recorder.stop()

        let audio = try AVAudioFile(forReading: file)
        guard audio.length > 0 else { return "" }
        let transcriber = try await model.value
        guard Self.active === self else { throw CancellationError() }

        return try await transcribe(audio, using: transcriber)
    }

    func transcribe(_ audio: AVAudioFile, using transcriber: SpeechTranscriber) async throws -> String {
        let analyzer = SpeechAnalyzer(modules: [transcriber])
        self.analyzer = analyzer
        async let text = Self.collect(transcriber)
        do {
            try await analyzer.start(inputAudioFile: audio, finishAfterFile: true)
            return try await text.trimmingCharacters(in: .whitespacesAndNewlines)
        } catch {
            await analyzer.cancelAndFinishNow()
            throw error
        }
    }

    private static func collect(_ transcriber: SpeechTranscriber) async throws -> String {
        var text = ""
        for try await result in transcriber.results where result.isFinal {
            text += String(result.text.characters)
        }
        return text
    }

    func dispose() {
        if Self.active === self { Self.active = nil }
        recorder?.stop()
        model?.cancel()
        if let analyzer {
            Task { await analyzer.cancelAndFinishNow() }
        }
        try? FileManager.default.removeItem(at: file)
    }
}

typealias DictationReply = @convention(c) (UnsafeMutableRawPointer, UnsafePointer<CChar>?, Bool) -> Void

private func microphoneAccess() async -> Bool {
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized:
        return true
    case .notDetermined:
        return await AVCaptureDevice.requestAccess(for: .audio)
    default:
        return false
    }
}

@_cdecl("comarchy_request_microphone")
func requestMicrophone(_: UnsafePointer<CChar>, _ reply: DictationReply, _ context: UnsafeMutableRawPointer) {
    guard #available(macOS 26.0, *) else {
        reply(context, "Dictation requires macOS 26 or later.", false)
        return
    }
    Task { @MainActor in
        if await microphoneAccess() {
            reply(context, nil, true)
        } else {
            reply(context, "Allow Comarchy in System Settings → Privacy & Security → Microphone.", false)
        }
    }
}

@_cdecl("comarchy_start_dictation")
func startDictation(_ rawToken: UnsafePointer<CChar>, _ reply: DictationReply, _ context: UnsafeMutableRawPointer) {
    guard #available(macOS 26.0, *) else {
        reply(context, "Dictation requires macOS 26 or later.", false)
        return
    }
    let token = String(cString: rawToken)
    Task { @MainActor in
        guard Dictation.active == nil else {
            reply(context, "Stop the current recording first.", false)
            return
        }
        let recording = Dictation(token: token)
        Dictation.active = recording
        do {
            try await recording.start()
            reply(context, nil, true)
        } catch {
            recording.dispose()
            reply(context, error.localizedDescription, false)
        }
    }
}

@_cdecl("comarchy_stop_dictation")
func stopDictation(_ rawToken: UnsafePointer<CChar>, _ reply: DictationReply, _ context: UnsafeMutableRawPointer) {
    guard #available(macOS 26.0, *) else {
        reply(context, "Dictation requires macOS 26 or later.", false)
        return
    }
    let token = String(cString: rawToken)
    Task { @MainActor in
        guard let recording = Dictation.active, recording.token == token else {
            reply(context, "Recording ended. Try dictating again.", false)
            return
        }
        do {
            let text = try await recording.stop()
            recording.dispose()
            reply(context, text, true)
        } catch {
            recording.dispose()
            reply(context, error.localizedDescription, false)
        }
    }
}

@_cdecl("comarchy_cancel_dictation")
func cancelDictation(_ rawToken: UnsafePointer<CChar>) {
    guard #available(macOS 26.0, *) else { return }
    let token = String(cString: rawToken)
    Task { @MainActor in
        if let recording = Dictation.active, recording.token == token {
            recording.dispose()
        }
    }
}
