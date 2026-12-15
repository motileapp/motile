import SwiftUI

/// Above a group chat's composer, who answers what it holds when a skill it names changes that:
/// the members that have the skill, or why not every skill it names runs.
struct AnsweringStrip: View {
    let answering: GroupAnswering
    /// The faces of the members it is about.
    let faces: [GroupFace]

    var body: some View {
        let color = answering.warning ? Color.themeWarning : Color.themeMutedForeground
        HStack(spacing: 7) {
            if answering.warning || faces.isEmpty {
                Image(.triangleAlert, size: .sm)
                    .foregroundStyle(color)
            } else {
                GroupFaces(faces: faces, size: .sm)
            }
            Text(answering.text)
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(color)
                .lineLimit(1)
                .truncationMode(.tail)
                .tooltip(answering.text)
            Spacer(minLength: 8)
        }
        .padding(.leading, 14)
        .modifier(ComposerStrip(edge: .top))
    }
}
