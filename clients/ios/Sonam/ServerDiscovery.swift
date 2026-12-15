import Foundation
import Network

/// Procura servidores Sonam na rede local por Bonjour/DNS-SD.
/// O servidor anuncia `_http._tcp` com TXT `app=sonam`; aqui cada anúncio é
/// resolvido para IP e porta (funciona mesmo quando `.local` não resolve no
/// navegador), e o resultado aparece como botão na tela de conexão.
final class ServerDiscovery: ObservableObject {
    struct Found: Identifiable, Hashable {
        let name: String
        let address: String
        var id: String { address }
    }

    @Published private(set) var servers: [Found] = []
    @Published private(set) var searching = false

    private var browser: NWBrowser?
    private var probes: [String: NWConnection] = [:]
    private let queue = DispatchQueue(label: "sonam.discovery")

    func start() {
        guard browser == nil else { return }
        let params = NWParameters()
        params.includePeerToPeer = false
        let browser = NWBrowser(for: .bonjourWithTXTRecord(type: "_http._tcp", domain: nil), using: params)
        browser.browseResultsChangedHandler = { [weak self] results, _ in
            self?.handle(results)
        }
        browser.stateUpdateHandler = { [weak self] state in
            DispatchQueue.main.async {
                switch state {
                case .ready: self?.searching = true
                case .failed, .cancelled: self?.searching = false
                default: break
                }
            }
        }
        self.browser = browser
        browser.start(queue: queue)
    }

    func stop() {
        browser?.cancel()
        browser = nil
        probes.values.forEach { $0.cancel() }
        probes.removeAll()
        DispatchQueue.main.async { self.searching = false }
    }

    private func handle(_ results: Set<NWBrowser.Result>) {
        for result in results {
            guard case let .service(name, _, _, _) = result.endpoint,
                  case let .bonjour(txt) = result.metadata,
                  txt["app"] == "sonam",
                  probes[name] == nil
            else { continue }
            resolve(name: name, endpoint: result.endpoint)
        }
        let alive = Set(results.compactMap { r -> String? in
            if case let .service(name, _, _, _) = r.endpoint { return name }
            return nil
        })
        DispatchQueue.main.async {
            self.servers.removeAll { !alive.contains($0.name) }
        }
    }

    /// Abre uma conexão TCP só para descobrir o IP e a porta do anúncio.
    private func resolve(name: String, endpoint: NWEndpoint) {
        let params = NWParameters.tcp
        if let ip = params.defaultProtocolStack.internetProtocol as? NWProtocolIP.Options {
            ip.version = .v4
        }
        let connection = NWConnection(to: endpoint, using: params)
        probes[name] = connection
        connection.stateUpdateHandler = { [weak self] state in
            guard let self else { return }
            switch state {
            case .ready:
                if case let .hostPort(host, port)? = connection.currentPath?.remoteEndpoint,
                   case let .ipv4(ip) = host {
                    let address = "http://\(ip):\(port.rawValue)"
                    let label = name.hasPrefix("Sonam ") ? String(name.dropFirst(6)) : name
                    DispatchQueue.main.async {
                        if !self.servers.contains(where: { $0.address == address }) {
                            self.servers.append(Found(name: label, address: address))
                        }
                    }
                }
                connection.cancel()
            case .failed, .cancelled:
                self.queue.async { self.probes[name] = nil }
            default:
                break
            }
        }
        connection.start(queue: queue)
    }
}
