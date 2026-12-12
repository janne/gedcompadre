# disged: Disgen till GEDCOM 7

`disged` läser databasen i Disgen 2025 (`Data/disgen.db`) och skriver en GEDZIP-fil (`.gdz`). Filen innehåller `gedcom.ged` i GEDCOM 7.0 och alla bilder, ljud och dokument som personerna hänvisar till. Disgens filer öppnas bara för läsning.

## Hur Disgens uppgifter skrivs

| Disgen | GEDCOM 7 |
|---|---|
| Person och Disgens referensnummer (`1:1535`) | `INDI` med samma ID som Disgens export (`@I01@`–`@I09@`, sedan `@I10@` …), `REFN` med `TYPE Disgen` |
| Namn, tilltalsnamn | `NAME Rut Ingeborg* /Andersson/` med `GIVN` och `SURN`. Tilltalsnamnet har `*` som i Disgen. |
| Född, Döpt, Död, Begravd, Konfirmation | `BIRT`, `CHR`, `DEAT`, `BURI`, `CONF` |
| Levde, Adress | `RESI` (Adress med `TYPE Adress`) |
| Flyttade | `EMIG` med platsen man flyttade från och `IMMI` med platsen man flyttade till |
| Inflyttad, Utflyttad | `IMMI`, `EMIG` |
| Yrke | `OCCU` med yrket som värde |
| Dödsorsak | `CAUS` i dödshändelsen |
| Special, Oforskat | `EVEN` med `TYPE` |
| Gift, Skild | `MARR`, `DIV` |
| Sambo, Särbo, Före äktenskap, Utom äktenskap | `EVEN` med `TYPE Relation - …` |
| Text, Extra text, Referens, Hypotes, Webbtext, Boktext | `NOTE` med radbrytningarna kvar. Andra typer än Text får `_TYPE`. |
| Kommentar och eget notisnamn | `TYPE` i händelsen |
| Datum | `DATE` med `ABT`, `BEF`, `AFT`, `BET … AND …`, `CAL`, `EST`, `FROM … TO …`. Tolkade datum och fritext står i `PHRASE`. |
| Plats | `PLAC` med Disgens fullständiga ortnamn, `MAP` med koordinater och `_PLACE` som pekar på platsposten |
| Källhänvisning med fritext | `SOUR @VOID@` med texten i `PAGE` |
| Disgen-källa och citering | `SOUR @S…@` med `PAGE`, `DATA`/`DATE`/`TEXT`, `QUAY` och `_IMAGE` för bild-ID hos ArkivDigital eller Riksarkivet |
| Källa | `SOUR`-post med `TITL`, `ABBR`, `AUTH`, `PUBL` och `_GROUP` för källgruppen |
| Bild, Webbild, Bokbild, Multimedia | `OBJE`-post med `FILE`, `FORM`, `MEDI` och bildtexten i `TITL`. Huvudbilden markeras med `_PRIM Y` vid länken. |
| Länk till fil eller webbsida | `OBJE`-post. Filen packas med om den finns i `DgPic`. |
| Anteckningar och fotnoter | läggs efter notisens text, med en tom rad emellan |
| Adoptivbarn, fosterbarn | `ADOP` och `FAMC` med `PEDI ADOPTED` eller `PEDI FOSTER` |
| Vittne | `ASSO` med `ROLE WITN` |
| Upprättad, ändrad | `CREA` och `CHAN` med datum och tid |
| Skyddad uppgift | `RESN PRIVACY` |

Familjer får ID efter Disgens interna nummer (`@F5005032@`), så att de är desamma vid nästa export. Disgens egen export numrerar familjerna om varje gång.

## Egna taggar

GEDCOM 7 kräver att egna taggar deklareras i filhuvudet (`HEAD.SCHMA`). Taggarnas URI pekar på avsnitten nedan.

### _home
`HEAD._HOME @I01@` – personen som Gedcompadre börjar med, den första personen i Disgen.

### _prim
`_PRIM Y` vid en `OBJE`-länk – personens huvudbild (Disgens *Föredragen*).

### _type
Notistyp för `NOTE` när den inte är Text, till exempel `Extra text` eller `Referens`. Under `NAME`: namntyp som GEDCOM saknar.

### _flag
`_FLAG @FLAG…@` – en flagga på personen.

### _flagdef
Post med en flaggas definition: `NAME` (flaggans text) och eventuellt `_COLOR`, `_STANDARD` och `_GROUPS`.

### _color
Flaggans färg som Windows-färgtal.

### _groups
Flaggans grupper i Disgen.

### _standard
`Y` för Disgens standardflaggor.

### _nodup
`_NODUP @I…@` – markerat i Disgen att personerna inte är dubbletter.

### _todo
`_TODO Y` på en `SNOTE`-post – en rad i Disgens att-göra-lista.

### _place
Post `0 @P…@ _PLACE` för en plats i Disgens ortregister: `NAME`, `PLAC` (fullständigt namn), `_KIND`, `_PARENT`, `_SEE`, `MAP`, `_RSV`, `_LANDSKAP` och platsens egna notiser och bilder. Under `PLAC` i en händelse pekar `_PLACE` på posten. Under en `NOTE` eller `OBJE` håller `_PLACE` en plats som hör till notisen.

### _kind
Platsens typ, till exempel *By*, *Kommun* eller *Land*.

### _parent
Den överordnade platsen.

### _see
Plats som Disgen hänvisar till (*Se*).

### _rsv
Församlingskod från Riksskatteverket.

### _landskap
Landskapets namn, med förkortningen i `ABBR`.

### _group
Källgruppen i Disgens källträd, till exempel `Kyrkoarkiv / Möklinta`.

### _image
Bild-ID hos en arkivtjänst för en citering, med tjänsten i `TYPE`.

### _alt
Bildens alternativtext.

### _dim
Bildens mått som Disgen sparat dem.

### _hidden
Namn som Disgen inte visar.

### _usenumber
Familjen använder nummer i Disgen.

### _relevance
Disgens relevans för en källhänvisning, en partner eller ett barn.

### _link
Den ursprungliga sökvägen för en länk i Disgen.

### _partner_name
Eget namn på partnerrollen.

### _comment
Kommentar till ett namn, en notis eller en bild.

### _date
Datum för ett namn, en notis eller en bild.

### _preposition
Disgens preposition för en plats.

## Vad som inte följer med

- Disgens internt id-nummer för notiser och tidpunkten när varje enskild notis ändrades.
- Inställningar för hur platser ritas på kartan.
- Disgens lista över importerade ortnamn (`ConvertedPlaces`).
- Källhänvisningar som hör till notiser som redan är borttagna.
