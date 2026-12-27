//! Every user-visible string of the app (Estonian only for now).
//! Keys follow docs/rewrite/research/06-ux.md §9. Counts are phrased
//! "label: number" so no plural forms are needed.

pub const APP_NAME: &str = "OR stardinimekiri";

pub const ALL: &str = "Kõik";
pub const SEARCH_PLACEHOLDER: &str = "Otsi nime, EOL või SI koodi";
pub const CLEAR_SEARCH: &str = "Tühjenda otsing";
pub const NEW_SHORT: &str = "Uus";
pub const NO_COMPETITORS_FOUND: &str = "Võistlejaid ei leitud.";
pub const LIST_EMPTY: &str = "Nimekiri on tühi. Otsi võistlejat nime või EOL koodi järgi.";
pub const LAST_NAME: &str = "Perekonnanimi";
pub const FIRST_NAME: &str = "Eesnimi";
pub const BORN_SHORT: &str = "Sünd";
pub const EOL_SHORT: &str = "EOL";
pub const KB_SPACE: &str = "Tühik";
pub const KB_CLEAR: &str = "Tühjenda";
pub const KB_HIDE: &str = "Peida";
pub const KB_BACKSPACE: &str = "Kustuta";
pub const SEE_ALL: &str = "Vaata kõiki";
pub const RECENTS_EMPTY: &str = "Registreerimisi veel pole.";
pub const COMPETITOR_DATA: &str = "Võistleja andmed";
pub const EOL_CODE: &str = "EOL kood";
pub const SI_CODE: &str = "SI kood";
pub const CLUB: &str = "Klubi";
pub const GENDER: &str = "Sugu";
pub const MALE: &str = "Mees";
pub const FEMALE: &str = "Naine";
pub const GENDER_SHORT_M: &str = "M";
pub const GENDER_SHORT_F: &str = "N";
pub const DOB: &str = "Sünniaeg";
pub const BIRTH_YEAR: &str = "Sünniaasta";
/// A correction takes the full date or the year alone.
pub const DOB_FORMAT_HINT: &str = "PP.KK.AAAA või AAAA";
pub const DOB_INVALID: &str = "Vigane kuupäev (PP.KK.AAAA)";
pub const FIX_DATA: &str = "Paranda andmeid";
pub const DATA_MISSING: &str = "Andmed puuduvad. Vali sugu ja sisesta sünniaeg.";
pub const CORRECTED_TAG: &str = "parandatud";
pub const CORRECTION_NOTE: &str = "Parandus saadetakse portaali.";
pub const WATERPROOF_MAP: &str = "Veekindel kaart";
pub const COURSE: &str = "Rada";
pub const COURSE_REQUIRED: &str = "Rada on kohustuslik";
pub const PREFERRED_COURSE: &str = "eelistus";
pub const NO_COURSES: &str = "Sellel võistlusel pole radu. Lisa rajad portaalis.";
pub const COMPETITION_GROUP: &str = "Võistlusgrupp";
pub const COMPETITION_GROUP_REQUIRED: &str = "Võistlusgrupp on kohustuslik";
pub const PAYMENT_METHOD: &str = "Makseviis";
pub const PAYMENT_CASH: &str = "Sula";
pub const PAYMENT_TRANSFER: &str = "Ülekanne";
pub const PAYMENT_DEBT: &str = "Võlg";
pub const PAYMENT_OTHER: &str = "Muu";
/// Paid outside the system: the amount to pay is 0.
pub const PAYMENT_STEBBY: &str = "Stebby";
/// A paying group chosen at the desk for someone who holds no voucher for it.
pub const NO_VOUCHER: &str = "Vautšerita";
pub const PAYMENT_GROUP: &str = "Maksegrupp";
pub const ADD_TO_GROUP_HINT: &str = "Võistleja lisatakse sellesse gruppi.";
pub const FULL_PRICE: &str = "Täishind";
pub const TO_PAY: &str = "Tasuda";
pub const CUSTOM_AMOUNT: &str = "Muu summa";
pub const SAVE: &str = "Salvesta";
pub const CANCEL: &str = "Loobu";
pub const CLOSE: &str = "Sulge";
pub const BACK: &str = "Tagasi";
pub const REMOVE_REGISTRATION: &str = "Eemalda registreerimine";
pub const UNDO: &str = "Võta tagasi";
pub const FAILED_SAVE_RETRY: &str = "Salvestamine ebaõnnestus. Proovi uuesti.";
pub const RETRY: &str = "Proovi uuesti";
pub const REGISTRATION: &str = "Registreerimine";
pub const ADD_NEW_COMPETITOR: &str = "Lisa uus võistleja";
pub const RESERVED_CODE: &str = "Reserveeritud kood";
pub const MANUAL_EOL: &str = "Käsitsi EOL";
pub const NO_RESERVED_CODES: &str = "Reserveeritud koode pole saadaval.";
pub const EOL_NUMBER_REQUIRED: &str = "Valige reserveeritud kood või sisestage EOL number.";
pub const EOL_IN_USE: &str = "See EOL kood on juba kasutusel.";
pub const OPEN_COMPETITOR: &str = "Ava võistleja";
pub const EVENT_SELECT: &str = "Vali võistlus";
pub const EVENT_TODAY: &str = "TÄNA";
pub const EVENTS_UPCOMING: &str = "Tulekul";
pub const EVENTS_PAST: &str = "Toimunud";
pub const EVENT_NONE: &str = "Võistlusi pole";
pub const EVENT_NONE_HINT: &str = "Lisa võistlus portaalis ja sünkrooni.";
pub const WRONG_DATE_WARNING_TITLE: &str = "Vale kuupäev";
pub const OPEN_ANYWAY: &str = "Ava ikkagi";
pub const REG_TIME: &str = "Reg aeg";
pub const NAME: &str = "Nimi";
pub const PAID: &str = "Tasutud";
pub const INFO_PAGES: &str = "Infolehed";
pub const SYNC_TITLE: &str = "Sünkroonimine";
pub const SYNC_RUNNING: &str = "Sünkroonib…";
pub const SYNC_OFFLINE: &str = "Võrguta";
pub const SYNC_ERROR: &str = "Sünkroonimise viga";
pub const NEVER: &str = "Mitte kunagi";
pub const SYNC_SAFE_NOTE: &str = "Kõik registreerimised on tahvlis salvestatud. Need saadetakse portaali kohe, kui võrk taastub.";
pub const ERROR_DETAILS: &str = "Vea üksikasjad";
pub const FORCE_SYNC: &str = "Sünkrooni kohe";
pub const REFRESH_ALL: &str = "Laadi kõik uuesti";
pub const REFRESH_YES: &str = "Jah, laadi uuesti";
pub const REFRESH_CONFIRM: &str = "Kõik portaali andmed laaditakse uuesti. See võib võtta mitu minutit. Tahvlis salvestatud registreerimised jäävad alles.";
pub const SYNC_WAITING: &str = "Sünkroonimine pole veel alanud.";
pub const SYNC_OK: &str = "Ühendus portaaliga on korras.";
pub const SYNC_NO_LINK: &str = "Portaaliga pole praegu ühendust.";
pub const NOT_PAIRED: &str = "Tahvel pole portaaliga seotud.";
pub const NOT_PAIRED_ADVICE: &str = "Registreerida saab ka ilma. Portaali saatmiseks vajuta „Seo uuesti“ ja sisesta portaalist saadud ühenduskood.";
pub const DEVICE_REJECTED: &str = "Portaal ei tunne enam seda tahvlit.";
pub const DEVICE_REJECTED_ADVICE: &str = "Registreerimine töötab edasi ja kõik jääb tahvlisse alles. Palu korraldajalt portaalist uus ühenduskood ja vajuta „Seo uuesti“.";
pub const NEEDS_UPDATE: &str = "Rakendus on portaali jaoks liiga vana.";
pub const NEEDS_UPDATE_ADVICE: &str = "Registreerimine töötab edasi ja kõik jääb tahvlisse alles. Andmed saadetakse portaali pärast rakenduse uuendamist. Teata korraldajale.";
/// On the header chip while the portal refuses this tablet.
pub const CHIP_PAIR_AGAIN: &str = "Vaja uuesti siduda";
pub const CHIP_UPDATE: &str = "Vaja uuendada";
/// Added to the header chip's name while the journal file cannot be written.
pub const CHIP_BACKUP_FAILED: &str = "varukoopia viga";
pub const BACKUP_FAILED: &str = "Varukoopia faili ei saa kirjutada.";
pub const BACKUP_FAILED_ADVICE: &str = "Salvestatud registreerimised on tahvli andmebaasis alles ja registreerida võib edasi. Teata korraldajale.";
pub const LANE_CORE: &str = "võistluste andmeid";
pub const LANE_REGISTRATIONS: &str = "registreerimisi";
pub const LANE_DIRECTORY: &str = "võistlejaid";
pub const SETTINGS: &str = "Seaded";
pub const TEXT_SIZE: &str = "Teksti suurus";
pub const KEYBOARD: &str = "Klaviatuur";
pub const KEYBOARD_APP: &str = "Rakenduse klaviatuur";
/// No keyboard on the screen: a hardware keyboard is plugged in.
pub const KEYBOARD_NONE: &str = "Füüsiline klaviatuur";
pub const TEXT_SMALLER: &str = "Väiksem tekst";
pub const TEXT_LARGER: &str = "Suurem tekst";
/// The sample row under the text-size buttons: last name, first name, club.
pub const SAMPLE_ROW: (&str, &str, &str) = ("Tamm", "Mari", "OK Võru");
pub const SI_READER: &str = "SI";
pub const SI_READER_TITLE: &str = "SI lugeja";
pub const SI_CONNECTED: &str = "SI lugeja ühendatud";
pub const SI_NOT_CONNECTED: &str = "SI lugeja pole ühendatud";
pub const NOT_CONNECTED: &str = "Pole ühendatud";
pub const ADVANCED: &str = "Täpsemalt";
pub const PORTAL_ADDRESS: &str = "Portaali aadress";
pub const DEVICE_NAME: &str = "Seade";
pub const PAIRING_CODE: &str = "Ühenduskood";
pub const REPAIR: &str = "Seo uuesti";
pub const PAIR: &str = "Seo portaaliga";
pub const DATA_DIR: &str = "Andmekaust";
pub const VERSION: &str = "Versioon";
pub const SETUP_TITLE: &str = "Seadistamine";
pub const SETUP_INTRO: &str = "Ühenda tahvel portaaliga. Selleks on vaja internetiühendust.";
pub const SETUP_REPAIR_INTRO: &str =
    "Sisesta portaalist saadud uus ühenduskood. Tahvlis olevad andmed jäävad alles.";
pub const SETUP_INCOMPLETE: &str = "Sisesta portaali aadress ja ühenduskood.";
pub const NOT_ENCRYPTED: &str = "Ühendus ei ole krüpteeritud (http://).";
pub const CONNECT: &str = "Ühenda";
pub const CONNECTING: &str = "Ühendan…";
pub const CONTINUE_OFFLINE: &str = "Jätka ühenduseta";
pub const CONTINUE: &str = "Jätka";
pub const CONNECT_FAILED: &str = "Ühendamine ebaõnnestus.";
pub const DOWNLOADING: &str = "Laadin andmeid…";
pub const DOWNLOAD_BACKGROUND: &str = "Võid jätkata: allalaadimine käib taustal edasi.";
pub const DOWNLOAD_FAILED: &str = "Allalaadimine katkes.";
/// Short column titles of the registrations table.
pub const GROUP_SHORT: &str = "Grupp";
pub const PAYER_SHORT: &str = "Maksab";

pub const LOADING: &str = "Laadin…";
pub const CANNOT_START: &str = "Rakendust ei saa käivitada";
pub const ALREADY_RUNNING: &str = "Rakendus juba töötab.";
pub const STORE_STOPPED: &str = "Salvestamine on peatunud. Sulge rakendus ja ava see uuesti.";
/// Shown with [`FAILED_SAVE_RETRY`] when the store could not record a save.
pub const NOT_SAVED: &str = "EI SALVESTATUD";
pub const SAVING: &str = "Salvestan…";
pub const AMOUNT_INVALID: &str = "Vigane summa";
pub const BIRTH_YEAR_INVALID: &str = "Vigane sünniaasta";
/// A competitor added at the desk: the register has not named them yet.
pub const UNNAMED: &str = "Nimeta võistleja";
pub const COURSE_UNDECIDED: &str = "?";
pub const COURSE_LOCKED: &str = "Rada on kaardieelistuse järgi lukus.";
pub const NO_GROUPS: &str = "Sobivat võistlusgruppi pole. Kontrolli sugu ja sünniaega.";

pub fn list_count(count: usize) -> String {
    format!("Nimekirjas: {count}")
}

pub fn found_count(count: usize) -> String {
    format!("Leitud: {count}")
}

pub fn search_limit(count: usize) -> String {
    format!("Näitan {count} esimest. Täpsusta otsingut.")
}

pub fn add_with_code(code: &str) -> String {
    format!("Lisa uus võistleja koodiga {code}")
}

pub fn recent_registrations(count: usize) -> String {
    format!("Viimased registreerimised ({count})")
}

pub fn last_n(count: usize) -> String {
    format!("Viimased {count}")
}

pub fn registered_at(time: &str) -> String {
    format!("Registreeritud {time}")
}

pub fn paying_group(group: &str) -> String {
    format!("Maksab: {group}")
}

/// Shown next to the paying group in the registration panel.
pub fn vouchers_left(count: usize) -> String {
    format!("Vautšereid alles: {count}")
}

pub fn reset_amount(amount: &str) -> String {
    format!("Taasta {amount}")
}

pub fn save_with_amount(amount: &str) -> String {
    format!("Salvesta · {amount}")
}

pub fn toast_saved(name: &str, course: &str, amount: &str) -> String {
    format!("Salvestatud: {name} · {course} · {amount}")
}

pub fn toast_removed(name: &str) -> String {
    format!("Registreerimine eemaldatud: {name}")
}

pub fn wrong_date_confirm(date: &str) -> String {
    format!("See võistlus ei toimu täna ({date}). Kas avada ikkagi?")
}

pub fn wrong_date_save_note(date: &str) -> String {
    format!("Võistlus ei toimu täna: {date}")
}

pub fn open_today_event(name: &str) -> String {
    format!("Ava tänane võistlus: {name}")
}

pub fn registered_competitors(count: usize) -> String {
    format!("Registreeritud võistlejad ({count})")
}

pub fn total_amount(amount: &str) -> String {
    format!("Kokku {amount}")
}

pub fn pending_count(count: usize) -> String {
    format!("{count} ootel")
}

pub fn last_sync(time: &str) -> String {
    format!("Viimane sünkroonimine: {time}")
}

pub fn pending_changes(count: u64) -> String {
    format!("Portaali saatmist ootab muudatusi: {count}")
}

pub fn last_error(reason: &str) -> String {
    format!("Viimane viga: {reason}")
}

/// `0.1.0`, or `0.1.0 (järk 412)` for a numbered build.
pub fn version(version: &str, build: Option<&str>) -> String {
    match build {
        Some(build) => format!("{version} (järk {build})"),
        None => version.to_owned(),
    }
}

pub fn percent(value: u32) -> String {
    format!("{value} %")
}

pub fn paired_as(device: &str) -> String {
    format!("Ühendatud: {device}")
}

/// `what` is one of the `LANE_` names.
pub fn downloading(what: &str, remaining: u64) -> String {
    format!("Laadin {what}… jäänud {}", grouped(remaining as usize))
}

/// A registration made on another day: `12.12 14:32`.
pub fn day_time(day: u8, month: u8, time: &str) -> String {
    format!("{day:02}.{month:02} {time}")
}

pub fn registrations_total(count: usize, amount: &str) -> String {
    format!("Registreerimisi: {count} · Tasutud kokku: {amount}")
}

/// One payment method in the totals of the registrations table.
pub fn method_total(method: &str, count: usize, amount: &str) -> String {
    format!("{method}: {count} tk · {amount}")
}

/// A card was read over unsaved input. `owner` is who holds it, when one
/// person does. Toasts are one line: keep these short.
pub fn si_card_waiting(card: u32, owner: Option<&str>) -> String {
    match owner {
        Some(name) => format!("SI-kaart ootab: {name}. Salvesta või loobu enne."),
        None => format!("SI-kaart {card} ootab. Salvesta või loobu enne."),
    }
}

pub fn si_card_unknown(card: u32) -> String {
    format!("SI {card}: selle kaardiga võistlejat ei leitud.")
}

pub fn si_card_shared(card: u32) -> String {
    format!("SI {card}: kaart on mitmel võistlejal. Vali nimekirjast.")
}

pub fn si_reader_on(port: &str) -> String {
    format!("{SI_CONNECTED} ({port})")
}

/// The SI reader's line in the settings.
pub fn connected_on(port: &str) -> String {
    format!("Ühendatud ({port})")
}

/// Why sync or pairing failed, in Estonian. The sync thread gives short
/// English reasons; one this table does not know is shown as it is.
pub fn sync_reason(reason: &str) -> String {
    let known = [
        ("wrong or expired code", "Vale või aegunud ühenduskood."),
        ("no network", "Võrguühendus puudub."),
        ("connection failed", "Võrguühendus puudub."),
        ("io:", "Võrguühendus puudub või portaal ei vasta."),
        (
            "host not found",
            "Portaali aadressi ei leitud. Kontrolli aadressi ja võrguühendust.",
        ),
        ("bad uri", "Portaali aadress on vigane."),
        ("http:", "Portaali aadress on vigane."),
        ("timeout", "Portaal ei vastanud õigel ajal."),
        (
            "the answer did not come from the portal",
            "Vastus ei tulnud portaalist. Kontrolli aadressi ja WiFi-võrku sisselogimist.",
        ),
        (
            "redirect",
            "Vastus ei tulnud portaalist. Kontrolli aadressi ja WiFi-võrku sisselogimist.",
        ),
        (
            "the portal asked to wait",
            "Portaal palus oodata. Proovi mõne aja pärast uuesti.",
        ),
        (
            "the upload is too large",
            "Saadetis oli portaali jaoks liiga suur. Proovin väiksemaga.",
        ),
        (
            "the portal holds another history of this tablet",
            "Portaalis on sellest tahvlist teine ajalugu. Saadan kõik uuesti.",
        ),
    ];
    if let Some(status) = reason.strip_prefix("the portal answered HTTP ") {
        return format!("Portaal vastas veaga (HTTP {status}).");
    }
    match known
        .iter()
        .find(|(english, _)| reason.starts_with(english))
    {
        Some((_, estonian)) => (*estonian).to_owned(),
        None => reason.to_owned(),
    }
}

pub fn downloading_directory(done: usize, total: usize) -> String {
    format!("Laadin võistlejaid… {} / {}", grouped(done), grouped(total))
}

/// `19.12.2026`.
pub fn date(year: i16, month: u8, day: u8) -> String {
    format!("{day:02}.{month:02}.{year}")
}

/// A course length: `2,1 km`.
pub fn km(metres: u32) -> String {
    format!("{},{} km", metres / 1000, metres % 1000 / 100)
}

/// Money the Estonian way: `5,00 €`, `1 234,50 €`.
pub fn eur(cents: i64) -> String {
    let sign = if cents < 0 { "−" } else { "" };
    let cents = cents.unsigned_abs();
    format!(
        "{sign}{},{:02} €",
        grouped((cents / 100) as usize),
        cents % 100
    )
}

/// Thousands separated by a no-break space: `23 400`.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_reasons_are_translated_and_unknown_ones_kept() {
        assert_eq!(
            sync_reason("wrong or expired code"),
            "Vale või aegunud ühenduskood."
        );
        assert_eq!(sync_reason("no network"), "Võrguühendus puudub.");
        assert_eq!(
            sync_reason("timeout: global"),
            "Portaal ei vastanud õigel ajal."
        );
        assert_eq!(
            sync_reason("the portal answered HTTP 502: bad gateway"),
            "Portaal vastas veaga (HTTP 502: bad gateway)."
        );
        assert_eq!(
            sync_reason("events[0].seq must be an integer"),
            "events[0].seq must be an integer"
        );
    }

    #[test]
    fn money_and_grouping() {
        assert_eq!(eur(500), "5,00 €");
        assert_eq!(eur(5), "0,05 €");
        assert_eq!(eur(123_450), "1\u{a0}234,50 €");
        assert_eq!(eur(-250), "−2,50 €");
        assert_eq!(
            (date(2026, 3, 5), km(2140), km(800)),
            ("05.03.2026".into(), "2,1 km".into(), "0,8 km".into())
        );
        assert_eq!(
            downloading_directory(23_400, 50_000),
            "Laadin võistlejaid… 23\u{a0}400 / 50\u{a0}000"
        );
    }
}
