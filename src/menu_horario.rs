use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Tz;
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

use crate::personalities::ResolvedPersonality;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneRegion {
    pub country: String,
    pub zones: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuClock {
    pub greeting: String,
    pub period: &'static str,
    pub time: String,
    pub source: &'static str,
    pub country: String,
}

static PN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d{7,15})(?::\d+)?@s\.whatsapp\.net$").expect("valid pn regex")
});

fn region_name_es(code: &str) -> &'static str {
    match code {
        "AC" => "Isla de la Ascensión",
        "AD" => "Andorra",
        "AE" => "Emiratos Árabes Unidos",
        "AF" => "Afganistán",
        "AG" => "Antigua y Barbuda",
        "AI" => "Anguila",
        "AL" => "Albania",
        "AM" => "Armenia",
        "AO" => "Angola",
        "AR" => "Argentina",
        "AS" => "Samoa Americana",
        "AT" => "Austria",
        "AU" => "Australia",
        "AW" => "Aruba",
        "AX" => "Islas Åland",
        "AZ" => "Azerbaiyán",
        "BA" => "Bosnia y Herzegovina",
        "BB" => "Barbados",
        "BD" => "Bangladés",
        "BE" => "Bélgica",
        "BF" => "Burkina Faso",
        "BG" => "Bulgaria",
        "BH" => "Baréin",
        "BI" => "Burundi",
        "BJ" => "Benín",
        "BL" => "San Bartolomé",
        "BM" => "Bermudas",
        "BN" => "Brunéi",
        "BO" => "Bolivia",
        "BQ" => "Caribe neerlandés",
        "BR" => "Brasil",
        "BS" => "Bahamas",
        "BT" => "Bután",
        "BW" => "Botsuana",
        "BY" => "Bielorrusia",
        "BZ" => "Belice",
        "CA" => "Canadá",
        "CC" => "Islas Cocos",
        "CD" => "República Democrática del Congo",
        "CF" => "República Centroafricana",
        "CG" => "República del Congo",
        "CH" => "Suiza",
        "CI" => "Costa de Marfil",
        "CK" => "Islas Cook",
        "CL" => "Chile",
        "CM" => "Camerún",
        "CN" => "China",
        "CO" => "Colombia",
        "CR" => "Costa Rica",
        "CU" => "Cuba",
        "CV" => "Cabo Verde",
        "CW" => "Curazao",
        "CX" => "Isla de Navidad",
        "CY" => "Chipre",
        "CZ" => "Chequia",
        "DE" => "Alemania",
        "DJ" => "Yibuti",
        "DK" => "Dinamarca",
        "DM" => "Dominica",
        "DO" => "República Dominicana",
        "DZ" => "Argelia",
        "EC" => "Ecuador",
        "EE" => "Estonia",
        "EG" => "Egipto",
        "EH" => "Sáhara Occidental",
        "ER" => "Eritrea",
        "ES" => "España",
        "ET" => "Etiopía",
        "FI" => "Finlandia",
        "FJ" => "Fiyi",
        "FK" => "Islas Malvinas",
        "FM" => "Micronesia",
        "FO" => "Islas Feroe",
        "FR" => "Francia",
        "GA" => "Gabón",
        "GB" => "Reino Unido",
        "GD" => "Granada",
        "GE" => "Georgia",
        "GF" => "Guayana Francesa",
        "GG" => "Guernesey",
        "GH" => "Ghana",
        "GI" => "Gibraltar",
        "GL" => "Groenlandia",
        "GM" => "Gambia",
        "GN" => "Guinea",
        "GP" => "Guadalupe",
        "GQ" => "Guinea Ecuatorial",
        "GR" => "Grecia",
        "GS" => "Islas Georgia del Sur y Sandwich del Sur",
        "GT" => "Guatemala",
        "GU" => "Guam",
        "GW" => "Guinea-Bisáu",
        "GY" => "Guyana",
        "HK" => "RAE de Hong Kong (China)",
        "HN" => "Honduras",
        "HR" => "Croacia",
        "HT" => "Haití",
        "HU" => "Hungría",
        "ID" => "Indonesia",
        "IE" => "Irlanda",
        "IL" => "Israel",
        "IM" => "Isla de Man",
        "IN" => "India",
        "IO" => "Territorio Británico del Océano Índico",
        "IQ" => "Irak",
        "IR" => "Irán",
        "IS" => "Islandia",
        "IT" => "Italia",
        "JE" => "Jersey",
        "JM" => "Jamaica",
        "JO" => "Jordania",
        "JP" => "Japón",
        "KE" => "Kenia",
        "KG" => "Kirguistán",
        "KH" => "Camboya",
        "KI" => "Kiribati",
        "KM" => "Comoras",
        "KN" => "San Cristóbal y Nieves",
        "KP" => "Corea del Norte",
        "KR" => "Corea del Sur",
        "KW" => "Kuwait",
        "KY" => "Islas Caimán",
        "KZ" => "Kazajistán",
        "LA" => "Laos",
        "LB" => "Líbano",
        "LC" => "Santa Lucía",
        "LI" => "Liechtenstein",
        "LK" => "Sri Lanka",
        "LR" => "Liberia",
        "LS" => "Lesoto",
        "LT" => "Lituania",
        "LU" => "Luxemburgo",
        "LV" => "Letonia",
        "LY" => "Libia",
        "MA" => "Marruecos",
        "MC" => "Mónaco",
        "MD" => "Moldavia",
        "MF" => "San Martín",
        "MG" => "Madagascar",
        "MH" => "Islas Marshall",
        "MK" => "Macedonia del Norte",
        "ML" => "Mali",
        "MN" => "Mongolia",
        "MO" => "RAE de Macao (China)",
        "MP" => "Islas Marianas del Norte",
        "MQ" => "Martinica",
        "MR" => "Mauritania",
        "MS" => "Montserrat",
        "MT" => "Malta",
        "MU" => "Mauricio",
        "MV" => "Maldivas",
        "MW" => "Malaui",
        "MX" => "México",
        "MY" => "Malasia",
        "MZ" => "Mozambique",
        "NA" => "Namibia",
        "NC" => "Nueva Caledonia",
        "NE" => "Níger",
        "NF" => "Isla Norfolk",
        "NG" => "Nigeria",
        "NI" => "Nicaragua",
        "NL" => "Países Bajos",
        "NO" => "Noruega",
        "NP" => "Nepal",
        "NR" => "Nauru",
        "NU" => "Niue",
        "NZ" => "Nueva Zelanda",
        "OM" => "Omán",
        "PA" => "Panamá",
        "PE" => "Perú",
        "PF" => "Polinesia Francesa",
        "PG" => "Papúa Nueva Guinea",
        "PH" => "Filipinas",
        "PK" => "Pakistán",
        "PL" => "Polonia",
        "PM" => "San Pedro y Miquelón",
        "PR" => "Puerto Rico",
        "PS" => "Territorios Palestinos",
        "PT" => "Portugal",
        "PW" => "Palaos",
        "PY" => "Paraguay",
        "QA" => "Catar",
        "RE" => "Reunión",
        "RO" => "Rumanía",
        "RS" => "Serbia",
        "RU" => "Rusia",
        "RW" => "Ruanda",
        "SA" => "Arabia Saudí",
        "SB" => "Islas Salomón",
        "SC" => "Seychelles",
        "SD" => "Sudán",
        "SE" => "Suecia",
        "SG" => "Singapur",
        "SH" => "Santa Elena",
        "SI" => "Eslovenia",
        "SJ" => "Svalbard y Jan Mayen",
        "SK" => "Eslovaquia",
        "SL" => "Sierra Leona",
        "SM" => "San Marino",
        "SN" => "Senegal",
        "SO" => "Somalia",
        "SR" => "Surinam",
        "SS" => "Sudán del Sur",
        "ST" => "Santo Tomé y Príncipe",
        "SV" => "El Salvador",
        "SX" => "Sint Maarten",
        "SY" => "Siria",
        "SZ" => "Esuatini",
        "TA" => "Tristán de Acuña",
        "TC" => "Islas Turcas y Caicos",
        "TD" => "Chad",
        "TG" => "Togo",
        "TH" => "Tailandia",
        "TJ" => "Tayikistán",
        "TK" => "Tokelau",
        "TL" => "Timor-Leste",
        "TM" => "Turkmenistán",
        "TN" => "Túnez",
        "TO" => "Tonga",
        "TR" => "Turquía",
        "TT" => "Trinidad y Tobago",
        "TV" => "Tuvalu",
        "TW" => "Taiwán",
        "TZ" => "Tanzania",
        "UA" => "Ucrania",
        "UG" => "Uganda",
        "US" => "Estados Unidos",
        "UY" => "Uruguay",
        "UZ" => "Uzbekistán",
        "VA" => "Ciudad del Vaticano",
        "VC" => "San Vicente y las Granadinas",
        "VE" => "Venezuela",
        "VG" => "Islas Vírgenes Británicas",
        "VI" => "Islas Vírgenes de EE. UU.",
        "VN" => "Vietnam",
        "VU" => "Vanuatu",
        "WF" => "Wallis y Futuna",
        "WS" => "Samoa",
        "XK" => "Kosovo",
        "YE" => "Yemen",
        "YT" => "Mayotte",
        "ZA" => "Sudáfrica",
        "ZM" => "Zambia",
        "ZW" => "Zimbabue",
        _ => "Desconocido",
    }
}

type RegionEntry = (&'static [&'static str], &'static [&'static str]);

static REGIONS: LazyLock<HashMap<&'static str, RegionEntry>> = LazyLock::new(|| {
    HashMap::from([
        ("1", (&["CA", "US"][..], &[][..])),
        ("7", (&["KZ", "RU"][..], &[][..])),
        ("20", (&["EG"][..], &["Africa/Cairo"][..])),
        ("27", (&["ZA"][..], &["Africa/Johannesburg"][..])),
        ("30", (&["GR"][..], &["Europe/Athens"][..])),
        ("31", (&["NL"][..], &["Europe/Amsterdam"][..])),
        ("32", (&["BE"][..], &["Europe/Brussels"][..])),
        ("33", (&["FR"][..], &["Europe/Paris"][..])),
        (
            "34",
            (
                &["ES"][..],
                &["Africa/Ceuta", "Atlantic/Canary", "Europe/Madrid"][..],
            ),
        ),
        ("36", (&["HU"][..], &["Europe/Budapest"][..])),
        (
            "39",
            (&["IT", "VA"][..], &["Europe/Rome", "Europe/Vatican"][..]),
        ),
        ("40", (&["RO"][..], &["Europe/Bucharest"][..])),
        ("41", (&["CH"][..], &["Europe/Zurich"][..])),
        ("43", (&["AT"][..], &["Europe/Vienna"][..])),
        (
            "44",
            (
                &["GB", "GG", "IM", "JE"][..],
                &[
                    "Europe/London",
                    "Europe/Guernsey",
                    "Europe/Isle_of_Man",
                    "Europe/Jersey",
                ][..],
            ),
        ),
        ("45", (&["DK"][..], &["Europe/Copenhagen"][..])),
        ("46", (&["SE"][..], &["Europe/Stockholm"][..])),
        (
            "47",
            (
                &["NO", "SJ"][..],
                &["Europe/Oslo", "Arctic/Longyearbyen"][..],
            ),
        ),
        ("48", (&["PL"][..], &["Europe/Warsaw"][..])),
        (
            "49",
            (&["DE"][..], &["Europe/Berlin", "Europe/Busingen"][..]),
        ),
        ("51", (&["PE"][..], &["America/Lima"][..])),
        (
            "52",
            (
                &["MX"][..],
                &[
                    "America/Bahia_Banderas",
                    "America/Cancun",
                    "America/Chihuahua",
                    "America/Ciudad_Juarez",
                    "America/Hermosillo",
                    "America/Matamoros",
                    "America/Mazatlan",
                    "America/Merida",
                    "America/Mexico_City",
                    "America/Monterrey",
                    "America/Ojinaga",
                    "America/Tijuana",
                ][..],
            ),
        ),
        ("53", (&["CU"][..], &["America/Havana"][..])),
        (
            "54",
            (
                &["AR"][..],
                &[
                    "America/Argentina/Buenos_Aires",
                    "America/Argentina/Catamarca",
                    "America/Argentina/Cordoba",
                    "America/Argentina/Jujuy",
                    "America/Argentina/La_Rioja",
                    "America/Argentina/Mendoza",
                    "America/Argentina/Rio_Gallegos",
                    "America/Argentina/Salta",
                    "America/Argentina/San_Juan",
                    "America/Argentina/San_Luis",
                    "America/Argentina/Tucuman",
                    "America/Argentina/Ushuaia",
                ][..],
            ),
        ),
        (
            "55",
            (
                &["BR"][..],
                &[
                    "America/Araguaina",
                    "America/Bahia",
                    "America/Belem",
                    "America/Boa_Vista",
                    "America/Campo_Grande",
                    "America/Cuiaba",
                    "America/Eirunepe",
                    "America/Fortaleza",
                    "America/Maceio",
                    "America/Manaus",
                    "America/Noronha",
                    "America/Porto_Velho",
                    "America/Recife",
                    "America/Rio_Branco",
                    "America/Santarem",
                    "America/Sao_Paulo",
                ][..],
            ),
        ),
        (
            "56",
            (
                &["CL"][..],
                &["America/Punta_Arenas", "America/Santiago", "Pacific/Easter"][..],
            ),
        ),
        ("57", (&["CO"][..], &["America/Bogota"][..])),
        ("58", (&["VE"][..], &["America/Caracas"][..])),
        (
            "60",
            (&["MY"][..], &["Asia/Kuala_Lumpur", "Asia/Kuching"][..]),
        ),
        (
            "61",
            (
                &["AU", "CC", "CX"][..],
                &[
                    "Australia/Lord_Howe",
                    "Antarctica/Macquarie",
                    "Australia/Hobart",
                    "Australia/Melbourne",
                    "Australia/Sydney",
                    "Australia/Broken_Hill",
                    "Australia/Brisbane",
                    "Australia/Lindeman",
                    "Australia/Adelaide",
                    "Australia/Darwin",
                    "Australia/Perth",
                    "Australia/Eucla",
                    "Indian/Cocos",
                    "Indian/Christmas",
                ][..],
            ),
        ),
        (
            "62",
            (
                &["ID"][..],
                &[
                    "Asia/Jakarta",
                    "Asia/Jayapura",
                    "Asia/Makassar",
                    "Asia/Pontianak",
                ][..],
            ),
        ),
        ("63", (&["PH"][..], &["Asia/Manila"][..])),
        (
            "64",
            (&["NZ"][..], &["Pacific/Auckland", "Pacific/Chatham"][..]),
        ),
        ("65", (&["SG"][..], &["Asia/Singapore"][..])),
        ("66", (&["TH"][..], &["Asia/Bangkok"][..])),
        (
            "76",
            (
                &["KZ"][..],
                &[
                    "Asia/Almaty",
                    "Asia/Aqtau",
                    "Asia/Aqtobe",
                    "Asia/Atyrau",
                    "Asia/Oral",
                    "Asia/Qostanay",
                    "Asia/Qyzylorda",
                ][..],
            ),
        ),
        (
            "77",
            (
                &["KZ"][..],
                &[
                    "Asia/Almaty",
                    "Asia/Aqtau",
                    "Asia/Aqtobe",
                    "Asia/Atyrau",
                    "Asia/Oral",
                    "Asia/Qostanay",
                    "Asia/Qyzylorda",
                ][..],
            ),
        ),
        ("81", (&["JP"][..], &["Asia/Tokyo"][..])),
        ("82", (&["KR"][..], &["Asia/Seoul"][..])),
        ("84", (&["VN"][..], &["Asia/Ho_Chi_Minh"][..])),
        ("86", (&["CN"][..], &["Asia/Shanghai", "Asia/Urumqi"][..])),
        ("90", (&["TR"][..], &["Europe/Istanbul"][..])),
        ("91", (&["IN"][..], &["Asia/Kolkata"][..])),
        ("92", (&["PK"][..], &["Asia/Karachi"][..])),
        ("93", (&["AF"][..], &["Asia/Kabul"][..])),
        ("94", (&["LK"][..], &["Asia/Colombo"][..])),
        ("98", (&["IR"][..], &["Asia/Tehran"][..])),
        ("211", (&["SS"][..], &["Africa/Juba"][..])),
        (
            "212",
            (
                &["EH", "MA"][..],
                &["Africa/El_Aaiun", "Africa/Casablanca"][..],
            ),
        ),
        ("213", (&["DZ"][..], &["Africa/Algiers"][..])),
        ("216", (&["TN"][..], &["Africa/Tunis"][..])),
        ("218", (&["LY"][..], &["Africa/Tripoli"][..])),
        ("220", (&["GM"][..], &["Africa/Banjul"][..])),
        ("221", (&["SN"][..], &["Africa/Dakar"][..])),
        ("222", (&["MR"][..], &["Africa/Nouakchott"][..])),
        ("223", (&["ML"][..], &["Africa/Bamako"][..])),
        ("224", (&["GN"][..], &["Africa/Conakry"][..])),
        ("225", (&["CI"][..], &["Africa/Abidjan"][..])),
        ("226", (&["BF"][..], &["Africa/Ouagadougou"][..])),
        ("227", (&["NE"][..], &["Africa/Niamey"][..])),
        ("228", (&["TG"][..], &["Africa/Lome"][..])),
        ("229", (&["BJ"][..], &["Africa/Porto-Novo"][..])),
        ("230", (&["MU"][..], &["Indian/Mauritius"][..])),
        ("231", (&["LR"][..], &["Africa/Monrovia"][..])),
        ("232", (&["SL"][..], &["Africa/Freetown"][..])),
        ("233", (&["GH"][..], &["Africa/Accra"][..])),
        ("234", (&["NG"][..], &["Africa/Lagos"][..])),
        ("235", (&["TD"][..], &["Africa/Ndjamena"][..])),
        ("236", (&["CF"][..], &["Africa/Bangui"][..])),
        ("237", (&["CM"][..], &["Africa/Douala"][..])),
        ("238", (&["CV"][..], &["Atlantic/Cape_Verde"][..])),
        ("239", (&["ST"][..], &["Africa/Sao_Tome"][..])),
        ("240", (&["GQ"][..], &["Africa/Malabo"][..])),
        ("241", (&["GA"][..], &["Africa/Libreville"][..])),
        ("242", (&["CG"][..], &["Africa/Brazzaville"][..])),
        (
            "243",
            (&["CD"][..], &["Africa/Kinshasa", "Africa/Lubumbashi"][..]),
        ),
        ("244", (&["AO"][..], &["Africa/Luanda"][..])),
        ("245", (&["GW"][..], &["Africa/Bissau"][..])),
        ("246", (&["IO"][..], &["Indian/Chagos"][..])),
        ("247", (&["AC"][..], &["Atlantic/St_Helena"][..])),
        ("248", (&["SC"][..], &["Indian/Mahe"][..])),
        ("249", (&["SD"][..], &["Africa/Khartoum"][..])),
        ("250", (&["RW"][..], &["Africa/Kigali"][..])),
        ("251", (&["ET"][..], &["Africa/Addis_Ababa"][..])),
        ("252", (&["SO"][..], &["Africa/Mogadishu"][..])),
        ("253", (&["DJ"][..], &["Africa/Djibouti"][..])),
        ("254", (&["KE"][..], &["Africa/Nairobi"][..])),
        ("255", (&["TZ"][..], &["Africa/Dar_es_Salaam"][..])),
        ("256", (&["UG"][..], &["Africa/Kampala"][..])),
        ("257", (&["BI"][..], &["Africa/Bujumbura"][..])),
        ("258", (&["MZ"][..], &["Africa/Maputo"][..])),
        ("260", (&["ZM"][..], &["Africa/Lusaka"][..])),
        ("261", (&["MG"][..], &["Indian/Antananarivo"][..])),
        (
            "262",
            (&["RE", "YT"][..], &["Indian/Reunion", "Indian/Mayotte"][..]),
        ),
        ("263", (&["ZW"][..], &["Africa/Harare"][..])),
        ("264", (&["NA"][..], &["Africa/Windhoek"][..])),
        ("265", (&["MW"][..], &["Africa/Blantyre"][..])),
        ("266", (&["LS"][..], &["Africa/Maseru"][..])),
        ("267", (&["BW"][..], &["Africa/Gaborone"][..])),
        ("268", (&["SZ"][..], &["Africa/Mbabane"][..])),
        ("269", (&["KM"][..], &["Indian/Comoro"][..])),
        ("290", (&["SH"][..], &["Atlantic/St_Helena"][..])),
        ("291", (&["ER"][..], &["Africa/Asmara"][..])),
        ("297", (&["AW"][..], &["America/Aruba"][..])),
        ("298", (&["FO"][..], &["Atlantic/Faroe"][..])),
        (
            "299",
            (
                &["GL"][..],
                &[
                    "America/Danmarkshavn",
                    "America/Nuuk",
                    "America/Scoresbysund",
                    "America/Thule",
                ][..],
            ),
        ),
        ("350", (&["GI"][..], &["Europe/Gibraltar"][..])),
        (
            "351",
            (
                &["PT"][..],
                &["Atlantic/Azores", "Atlantic/Madeira", "Europe/Lisbon"][..],
            ),
        ),
        ("352", (&["LU"][..], &["Europe/Luxembourg"][..])),
        ("353", (&["IE"][..], &["Europe/Dublin"][..])),
        ("354", (&["IS"][..], &["Atlantic/Reykjavik"][..])),
        ("355", (&["AL"][..], &["Europe/Tirane"][..])),
        ("356", (&["MT"][..], &["Europe/Malta"][..])),
        (
            "357",
            (&["CY"][..], &["Asia/Famagusta", "Asia/Nicosia"][..]),
        ),
        (
            "358",
            (
                &["FI", "AX"][..],
                &["Europe/Helsinki", "Europe/Mariehamn"][..],
            ),
        ),
        ("359", (&["BG"][..], &["Europe/Sofia"][..])),
        ("370", (&["LT"][..], &["Europe/Vilnius"][..])),
        ("371", (&["LV"][..], &["Europe/Riga"][..])),
        ("372", (&["EE"][..], &["Europe/Tallinn"][..])),
        ("373", (&["MD"][..], &["Europe/Chisinau"][..])),
        ("374", (&["AM"][..], &["Asia/Yerevan"][..])),
        ("375", (&["BY"][..], &["Europe/Minsk"][..])),
        ("376", (&["AD"][..], &["Europe/Andorra"][..])),
        ("377", (&["MC"][..], &["Europe/Monaco"][..])),
        ("378", (&["SM"][..], &["Europe/San_Marino"][..])),
        (
            "380",
            (&["UA"][..], &["Europe/Kyiv", "Europe/Simferopol"][..]),
        ),
        ("381", (&["RS"][..], &["Europe/Belgrade"][..])),
        ("383", (&["XK"][..], &["Europe/Belgrade"][..])),
        ("385", (&["HR"][..], &["Europe/Zagreb"][..])),
        ("386", (&["SI"][..], &["Europe/Ljubljana"][..])),
        ("387", (&["BA"][..], &["Europe/Sarajevo"][..])),
        ("389", (&["MK"][..], &["Europe/Skopje"][..])),
        ("420", (&["CZ"][..], &["Europe/Prague"][..])),
        ("421", (&["SK"][..], &["Europe/Bratislava"][..])),
        ("423", (&["LI"][..], &["Europe/Vaduz"][..])),
        (
            "500",
            (
                &["FK", "GS"][..],
                &["Atlantic/Stanley", "Atlantic/South_Georgia"][..],
            ),
        ),
        ("501", (&["BZ"][..], &["America/Belize"][..])),
        ("502", (&["GT"][..], &["America/Guatemala"][..])),
        ("503", (&["SV"][..], &["America/El_Salvador"][..])),
        ("504", (&["HN"][..], &["America/Tegucigalpa"][..])),
        ("505", (&["NI"][..], &["America/Managua"][..])),
        ("506", (&["CR"][..], &["America/Costa_Rica"][..])),
        ("507", (&["PA"][..], &["America/Panama"][..])),
        ("508", (&["PM"][..], &["America/Miquelon"][..])),
        ("509", (&["HT"][..], &["America/Port-au-Prince"][..])),
        (
            "590",
            (
                &["BL", "GP", "MF"][..],
                &[
                    "America/St_Barthelemy",
                    "America/Guadeloupe",
                    "America/Marigot",
                ][..],
            ),
        ),
        ("591", (&["BO"][..], &["America/La_Paz"][..])),
        ("592", (&["GY"][..], &["America/Guyana"][..])),
        (
            "593",
            (&["EC"][..], &["America/Guayaquil", "Pacific/Galapagos"][..]),
        ),
        ("594", (&["GF"][..], &["America/Cayenne"][..])),
        ("595", (&["PY"][..], &["America/Asuncion"][..])),
        ("596", (&["MQ"][..], &["America/Martinique"][..])),
        ("597", (&["SR"][..], &["America/Paramaribo"][..])),
        ("598", (&["UY"][..], &["America/Montevideo"][..])),
        (
            "599",
            (
                &["BQ", "CW"][..],
                &["America/Kralendijk", "America/Curacao"][..],
            ),
        ),
        ("670", (&["TL"][..], &["Asia/Dili"][..])),
        ("672", (&["NF"][..], &["Pacific/Norfolk"][..])),
        ("673", (&["BN"][..], &["Asia/Brunei"][..])),
        ("674", (&["NR"][..], &["Pacific/Nauru"][..])),
        (
            "675",
            (
                &["PG"][..],
                &["Pacific/Bougainville", "Pacific/Port_Moresby"][..],
            ),
        ),
        ("676", (&["TO"][..], &["Pacific/Tongatapu"][..])),
        ("677", (&["SB"][..], &["Pacific/Guadalcanal"][..])),
        ("678", (&["VU"][..], &["Pacific/Efate"][..])),
        ("679", (&["FJ"][..], &["Pacific/Fiji"][..])),
        ("680", (&["PW"][..], &["Pacific/Palau"][..])),
        ("681", (&["WF"][..], &["Pacific/Wallis"][..])),
        ("682", (&["CK"][..], &["Pacific/Rarotonga"][..])),
        ("683", (&["NU"][..], &["Pacific/Niue"][..])),
        ("685", (&["WS"][..], &["Pacific/Apia"][..])),
        (
            "686",
            (
                &["KI"][..],
                &["Pacific/Kanton", "Pacific/Kiritimati", "Pacific/Tarawa"][..],
            ),
        ),
        ("687", (&["NC"][..], &["Pacific/Noumea"][..])),
        ("688", (&["TV"][..], &["Pacific/Funafuti"][..])),
        (
            "689",
            (
                &["PF"][..],
                &["Pacific/Gambier", "Pacific/Marquesas", "Pacific/Tahiti"][..],
            ),
        ),
        ("690", (&["TK"][..], &["Pacific/Fakaofo"][..])),
        (
            "691",
            (
                &["FM"][..],
                &["Pacific/Chuuk", "Pacific/Kosrae", "Pacific/Pohnpei"][..],
            ),
        ),
        (
            "692",
            (&["MH"][..], &["Pacific/Kwajalein", "Pacific/Majuro"][..]),
        ),
        ("850", (&["KP"][..], &["Asia/Pyongyang"][..])),
        ("852", (&["HK"][..], &["Asia/Hong_Kong"][..])),
        ("853", (&["MO"][..], &["Asia/Macau"][..])),
        ("855", (&["KH"][..], &["Asia/Phnom_Penh"][..])),
        ("856", (&["LA"][..], &["Asia/Vientiane"][..])),
        ("880", (&["BD"][..], &["Asia/Dhaka"][..])),
        ("886", (&["TW"][..], &["Asia/Taipei"][..])),
        ("960", (&["MV"][..], &["Indian/Maldives"][..])),
        ("961", (&["LB"][..], &["Asia/Beirut"][..])),
        ("962", (&["JO"][..], &["Asia/Amman"][..])),
        ("963", (&["SY"][..], &["Asia/Damascus"][..])),
        ("964", (&["IQ"][..], &["Asia/Baghdad"][..])),
        ("965", (&["KW"][..], &["Asia/Kuwait"][..])),
        ("966", (&["SA"][..], &["Asia/Riyadh"][..])),
        ("967", (&["YE"][..], &["Asia/Aden"][..])),
        ("968", (&["OM"][..], &["Asia/Muscat"][..])),
        ("970", (&["PS"][..], &["Asia/Gaza", "Asia/Hebron"][..])),
        ("971", (&["AE"][..], &["Asia/Dubai"][..])),
        ("972", (&["IL"][..], &["Asia/Jerusalem"][..])),
        ("973", (&["BH"][..], &["Asia/Bahrain"][..])),
        ("974", (&["QA"][..], &["Asia/Qatar"][..])),
        ("975", (&["BT"][..], &["Asia/Thimphu"][..])),
        ("976", (&["MN"][..], &["Asia/Hovd", "Asia/Ulaanbaatar"][..])),
        ("977", (&["NP"][..], &["Asia/Kathmandu"][..])),
        ("992", (&["TJ"][..], &["Asia/Dushanbe"][..])),
        ("993", (&["TM"][..], &["Asia/Ashgabat"][..])),
        ("994", (&["AZ"][..], &["Asia/Baku"][..])),
        ("995", (&["GE"][..], &["Asia/Tbilisi"][..])),
        ("996", (&["KG"][..], &["Asia/Bishkek"][..])),
        (
            "998",
            (&["UZ"][..], &["Asia/Samarkand", "Asia/Tashkent"][..]),
        ),
        ("1242", (&["BS"][..], &["America/Nassau"][..])),
        ("1246", (&["BB"][..], &["America/Barbados"][..])),
        ("1264", (&["AI"][..], &["America/Anguilla"][..])),
        ("1268", (&["AG"][..], &["America/Antigua"][..])),
        ("1284", (&["VG"][..], &["America/Tortola"][..])),
        ("1340", (&["VI"][..], &["America/St_Thomas"][..])),
        ("1345", (&["KY"][..], &["America/Cayman"][..])),
        ("1441", (&["BM"][..], &["Atlantic/Bermuda"][..])),
        ("1473", (&["GD"][..], &["America/Grenada"][..])),
        ("1649", (&["TC"][..], &["America/Grand_Turk"][..])),
        ("1664", (&["MS"][..], &["America/Montserrat"][..])),
        ("1670", (&["MP"][..], &["Pacific/Saipan"][..])),
        ("1671", (&["GU"][..], &["Pacific/Guam"][..])),
        ("1684", (&["AS"][..], &["Pacific/Pago_Pago"][..])),
        ("1721", (&["SX"][..], &["America/Lower_Princes"][..])),
        ("1758", (&["LC"][..], &["America/St_Lucia"][..])),
        ("1767", (&["DM"][..], &["America/Dominica"][..])),
        ("1784", (&["VC"][..], &["America/St_Vincent"][..])),
        ("1787", (&["PR"][..], &["America/Puerto_Rico"][..])),
        ("1809", (&["DO"][..], &["America/Santo_Domingo"][..])),
        ("1829", (&["DO"][..], &["America/Santo_Domingo"][..])),
        ("1849", (&["DO"][..], &["America/Santo_Domingo"][..])),
        ("1868", (&["TT"][..], &["America/Port_of_Spain"][..])),
        ("1869", (&["KN"][..], &["America/St_Kitts"][..])),
        ("1876", (&["JM"][..], &["America/Jamaica"][..])),
        ("1939", (&["PR"][..], &["America/Puerto_Rico"][..])),
        ("4779", (&["SJ"][..], &["Arctic/Longyearbyen"][..])),
        ("2908", (&["TA"][..], &["Atlantic/St_Helena"][..])),
    ])
});

fn clock_at(now: DateTime<Utc>, tz_name: &str) -> Option<String> {
    let tz: Tz = tz_name.parse().ok()?;
    let local = now.with_timezone(&tz);
    Some(format!("{:02}:{:02}", local.hour(), local.minute()))
}

pub fn phone_region(jid: &str) -> Option<PhoneRegion> {
    let number = PN_RE.captures(jid)?.get(1)?.as_str();
    for size in [4usize, 3, 2, 1] {
        if number.len() < size {
            continue;
        }
        let code = &number[..size];
        if let Some((countries, zones)) = REGIONS.get(code) {
            let country = match code {
                "1" => "Norteamérica / Caribe (+1)".to_string(),
                "7" => "Rusia / Kazajistán (+7)".to_string(),
                _ => countries
                    .iter()
                    .map(|c| region_name_es(c))
                    .collect::<Vec<_>>()
                    .join(" / "),
            };
            return Some(PhoneRegion {
                country,
                zones: zones.to_vec(),
            });
        }
    }
    None
}

pub fn get_menu_clock(
    sender_jid: &str,
    sender: &str,
    personality: &ResolvedPersonality,
    now: DateTime<Utc>,
    menu_time_zone: Option<&str>,
) -> MenuClock {
    let region = phone_region(sender_jid).or_else(|| phone_region(sender));
    let estimated = region.as_ref().and_then(|r| {
        if r.zones.is_empty() {
            return None;
        }
        let times: Vec<Option<String>> = r.zones.iter().map(|z| clock_at(now, z)).collect();
        let first = times.first()?.as_ref()?;
        if times.iter().all(|t| t.as_deref() == Some(first.as_str())) {
            Some(first.clone())
        } else {
            None
        }
    });

    let (time, source) = if let Some(t) = estimated {
        (t, "estimada")
    } else {
        let fallback = menu_time_zone
            .and_then(|tz| clock_at(now, tz))
            .unwrap_or_else(|| format!("{:02}:{:02}", now.hour(), now.minute()));
        (fallback, "global")
    };

    let hour: u32 = time[..2].parse().unwrap_or(0);
    let period = if hour < 6 {
        "madrugada"
    } else if hour < 12 {
        "manana"
    } else if hour < 18 {
        "tarde"
    } else {
        "noche"
    };

    let (default_emoji, default_msg) = match period {
        "madrugada" => (
            "🌇",
            "Disfruta la buena vista, Por cierto ¿Porque tan temprano?",
        ),
        "manana" => ("🌅", "Hola buenos días"),
        "tarde" => ("🌁", "Hasta ahora, Como va tu día?"),
        _ => ("🌌", "Este día debe ser muy cansado, Ve a descansar."),
    };

    let custom = personality
        .command_greetings
        .get(period)
        .or_else(|| personality.menu.greetings.get(period));

    let greeting = match custom {
        Some(c) if !c.trim().is_empty() => c.trim().to_string(),
        _ => format!("{} {}", personality.emoji(default_emoji), default_msg),
    };

    MenuClock {
        greeting,
        period,
        time,
        source,
        country: region
            .map(|r| r.country)
            .unwrap_or_else(|| "No identificado".to_string()),
    }
}
