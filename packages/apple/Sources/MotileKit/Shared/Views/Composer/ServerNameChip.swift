import SwiftUI

/// A server's icon and name in the title of what stands in the composer's place, set apart as a
/// skill is in a message: on a wash of the title's colour, inside an edge.
struct ServerNameChip: View {
    let name: String
    let icon: ServerIcon
    let color: Color

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: SkillChip.radius, style: .continuous)
        HStack(spacing: scaled(SkillChip.gap)) {
            Image(icon.symbol, size: .sm)
            Text(name)
                .font(.ui(.sm, weight: .medium))
                .lineLimit(1)
        }
        .foregroundStyle(color)
        .padding(.leading, scaled(SkillChip.iconInset))
        .padding(.trailing, scaled(SkillChip.padding))
        .padding(.vertical, 1)
        .background(color.wash(), in: shape)
        .overlay { shape.strokeBorder(color.at(.colorTintChart), lineWidth: 1) }
    }
}
