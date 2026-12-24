import Foundation

/// The system's time zone, for the core's calendar (`vox_core::send_later`): the core works out 9:00 tomorrow and next
/// Monday, and asks the Mac only for the offset from UTC at an instant, from Foundation's `TimeZone`, so a day that
/// changes to or from summer time still sends at 9:00 on the clock.
public final class SystemClock: LocalClock, @unchecked Sendable {
    public static let shared = SystemClock()

    public func offsetAt(at: Int64) -> Int32 {
        Int32(TimeZone.current.secondsFromGMT(for: Date(timeIntervalSince1970: TimeInterval(at))))
    }
}

/// Send Later's and Remind Me's times from now, the core's, as dates; each asked for when chosen, so a menu left open
/// does not keep an old time.
public enum Later {
    public static var times: LaterTimes { laterTimes(clock: SystemClock.shared) }

    public static func inAnHour() -> Date { date(times.inAnHour) }
    public static func tomorrowMorning() -> Date { date(times.tomorrowMorning) }
    public static func nextMondayMorning() -> Date { date(times.nextMondayMorning) }

    /// The mornings' titles, "Tomorrow at 9:00" and "Next Monday at 9:00", in the core's words with the time as the
    /// system writes it (`Date.FormatStyle`: "9.00" in Danish, "9:00 AM" on a 12-hour clock), as Linux fills them from
    /// the desktop's clock.
    public static var words: LaterWords {
        let times = times
        return laterWords(tomorrow: clock(times.tomorrowMorning), nextMonday: clock(times.nextMondayMorning))
    }

    /// A time of day as the system writes it.
    public static func clock(_ seconds: Int64) -> String { date(seconds).formatted(date: .omitted, time: .shortened) }

    /// Why `date` cannot be scheduled, where it cannot ("Choose a time still to come").
    public static func refusal(_ date: Date) -> String? { laterRefusal(at: seconds(date)) }

    public static func date(_ seconds: Int64) -> Date { Date(timeIntervalSince1970: TimeInterval(seconds)) }
    public static func seconds(_ date: Date) -> Int64 { Int64(date.timeIntervalSince1970.rounded(.down)) }
}
