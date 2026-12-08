#if os(iOS)
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The button that attaches files to what is being written: from the photo library, from the
/// camera, or from the Files app. What is picked is copied into the client's own folder first, which
/// is where the core reads it from.
struct AttachMenu: View {
    /// Its plus turned into the cross that drops a dictation.
    var turned = false
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope
    @State private var picksPhotos = false
    @State private var picksFiles = false
    @State private var takesPhoto = false
    @State private var photos: [PhotosPickerItem] = []

    var body: some View {
        ActionMenu(
            picture: AnyView(
                Image(.plus, size: .xl)
                    .rotationEffect(.degrees(turned ? 45 : 0))
                    .animation(.easeOut(duration: DictationBar.crossfade), value: turned)
            ),
            help: "Attach files", round: true, tint: .themeForeground, margin: ComposerView.margin(leading: ComposerView.edge)
        ) {
            Button {
                picksPhotos = true
            } label: {
                Label("Photo Library", symbol: .images, size: .lg)
            }
            if UIImagePickerController.isSourceTypeAvailable(.camera) {
                Button {
                    takesPhoto = true
                } label: {
                    Label("Take Photo", symbol: .camera, size: .lg)
                }
            }
            Button {
                picksFiles = true
            } label: {
                Label("Choose Files", symbol: .folder, size: .lg)
            }
        }
        .photosPicker(isPresented: $picksPhotos, selection: $photos, maxSelectionCount: 10, matching: .any(of: [.images, .videos]))
        .onChange(of: photos) { attachPhotos() }
        .fileImporter(isPresented: $picksFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            guard case .success(let urls) = result else { return }
            attach(copies: urls)
        }
        .fullScreenCover(isPresented: $takesPhoto) {
            Camera { image in
                takesPhoto = false
                guard let image else { return }
                DispatchQueue.global(qos: .userInitiated).async {
                    guard let jpeg = image.jpegData(compressionQuality: 0.9), let file = ImageFiles.saveForAttaching(jpeg, type: .jpeg) else { return }
                    DispatchQueue.main.async { store.attach([file], in: scope) }
                }
            }
            .ignoresSafeArea()
        }
    }

    private func attachPhotos() {
        let picked = photos
        guard !picked.isEmpty else { return }
        photos = []
        for item in picked {
            let video = item.supportedContentTypes.contains { $0.conforms(to: .movie) }
            guard let id = store.prepareAttachment(in: scope, video: video) else { return }
            item.loadTransferable(type: PickedFile.self) { result in
                let file = try? result.get()?.url
                DispatchQueue.main.async { store.prepared(id, file: file) }
            }
        }
    }

    /// Files from other apps can only be read while the picker's permission lasts.
    private func attach(copies urls: [URL]) {
        DispatchQueue.global(qos: .userInitiated).async {
            let copies = urls.compactMap { url -> URL? in
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                return PickedFile.copy(url)
            }
            DispatchQueue.main.async { store.attach(copies, in: scope) }
        }
    }
}

/// A file the user picked, copied to where the client can keep reading it.
struct PickedFile: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .movie) { received in
            guard let copy = copy(received.file) else { throw CocoaError(.fileReadUnknown) }
            return PickedFile(url: copy)
        }
        FileRepresentation(importedContentType: .image) { received in
            guard let copy = copy(received.file) else { throw CocoaError(.fileReadUnknown) }
            return PickedFile(url: copy)
        }
    }

    /// Every file gets a folder of its own, so that two with one name are two files.
    static func copy(_ file: URL) -> URL? {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("motile-attachments", isDirectory: true)
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        let copy = folder.appendingPathComponent(file.lastPathComponent)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try FileManager.default.copyItem(at: file, to: copy)
        } catch {
            return nil
        }
        return copy
    }
}

private struct Camera: UIViewControllerRepresentable {
    let done: (UIImage?) -> Void

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ picker: UIImagePickerController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(done: done) }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let done: (UIImage?) -> Void

        init(done: @escaping (UIImage?) -> Void) {
            self.done = done
        }

        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            done(info[.originalImage] as? UIImage)
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
            done(nil)
        }
    }
}
#endif
