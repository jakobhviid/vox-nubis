import CoreGraphics

/// Several pictures in one bubble (the timeline's run of pictures sent alone one after another): the tiles' sizes, row
/// by row, so the bubble hugs them, as Messages lays out photos sent together. Its width follows the number of
/// pictures and their proportions, up to a single picture's width: two pictures sit in one row of one height, each at
/// its own proportions, the row as wide as they make it; of three, the first leads across the top, as wide as the
/// other two under it and no taller than `leadHeight`; four and more make a grid of square tiles, two to a row. A
/// tile is filled by its picture, so the lead and the grid's squares crop where the proportions differ, as
/// Messages' and Photos' grids do; the rows of two crop nothing.
enum Gallery {
    /// A single picture's widest, which the bubble does not pass.
    static let width: CGFloat = 320
    /// Between tiles.
    static let gap: CGFloat = 4
    /// The tallest a row of pictures stands, so two tall portraits do not fill the window.
    static let rowHeight: CGFloat = 240
    /// The narrowest a tile gets, so a panorama beside a portrait stays a picture.
    static let narrowest: CGFloat = 60
    /// The tallest the first of three stands over the other two.
    static let leadHeight: CGFloat = 180

    /// The tiles' sizes, row by row, for pictures of `aspects` (width over height; nil where the server gave none).
    static func rows(_ aspects: [CGFloat?]) -> [[CGSize]] {
        let shapes = aspects.map { aspect in min(max(aspect ?? 4 / 3, 0.4), 3) }
        switch shapes.count {
        case 0:
            return []
        case 1, 2:
            return [row(shapes, width: width)]
        case 3:
            // The first across the top, as wide as the two side by side under it.
            let under = row(Array(shapes[1..<3]), width: width)
            let across = rowWidth(under)
            return [[CGSize(width: across, height: min(leadHeight, (across / shapes[0]).rounded(.down)))], under]
        default:
            let side = ((width - gap) / 2).rounded(.down)
            return stride(from: 0, to: shapes.count, by: 2).map { start in
                Array(repeating: CGSize(width: side, height: side), count: min(2, shapes.count - start))
            }
        }
    }

    /// One row: the pictures at one height, their widths at their proportions, together no wider than `width`.
    static func row(_ shapes: [CGFloat], width: CGFloat) -> [CGSize] {
        let room = width - gap * CGFloat(shapes.count - 1)
        var height = min(rowHeight, room / shapes.reduce(0, +))
        // A tile kept at the narrowest (cropped to it) takes its room from the others.
        let narrow = shapes.filter { $0 * height < narrowest }
        let rest = shapes.filter { $0 * height >= narrowest }.reduce(0, +)
        if !narrow.isEmpty, rest > 0 {
            height = min(rowHeight, (room - narrowest * CGFloat(narrow.count)) / rest)
        }
        height = height.rounded(.down)
        return shapes.map { shape in CGSize(width: max(narrowest, (shape * height).rounded(.down)), height: height) }
    }

    static func rowWidth(_ row: [CGSize]) -> CGFloat {
        row.map(\.width).reduce(0, +) + gap * CGFloat(max(row.count - 1, 0))
    }

    /// The bubble's inside: its widest row.
    static func width(_ rows: [[CGSize]]) -> CGFloat {
        rows.map(rowWidth).max() ?? 0
    }
}
