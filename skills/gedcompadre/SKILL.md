---
name: gedcompadre
description: Undersök lokala GEDCOM-, zip- och GEDZIP-arkiv med ged när användaren frågar om personer, livshändelser, släktskap eller möjliga dubletter i sitt släktträd, och exportera från Disgen med disged.
---

Kör det medföljande skrivskyddade verktyget `ged`. Använd dess fullständiga sökväg om det saknas i PATH. Ange användarens arkiv med `--file "sökväg"`. Om arbetsmappen innehåller precis en .ged, .zip eller .gdz kan flaggan utelämnas. `ged` läser GEDCOM 5.5 och 7 i UTF-8, ANSEL och ANSI, och GEDZIP-filer (.gdz) från GEDCOM 7. Om flera hittas och användaren inte har valt arkiv, be om filnamnet.

- `ged info` ger antal personer och familjer samt GEDCOM-filens sökväg (inuti arkivet för zip).
- `ged search "förnamn efternamn"` ger person-ID, namn och levnadsår. Alla registrerade NAME-poster är sökbara med eller utan diakritiska tecken. Varje person visas en gång. `matched_name` anger den första matchande namnformen. Följ upp med ID så att namnar hålls isär. I filer från `disged` går det också att söka på Disgens referensnummer, till exempel `ged search 2:304`, och personens JSON har då `disgen_reference`.
- `ged person I196` ger personens registrerade händelser. Använd `ged person ID --full --json` för hela GEDCOM-personposten, familjerelationer, mediehänvisningar och länkade familje-, käll- och notisposter.
- `ged family I196` visar personen följd av rader med familje-ID, relation och släktingens ID, namn och levnadsår. Följ nästa persons ID om frågan gäller flera led.

`ged ancestors ID` listar alla registrerade anor. Med `--generations 4` visas högst fyra generationer bakåt. Föräldrar är generation 1. Varje ana visas en gång med en kortaste kedja av person-ID:n från startpersonen.

`ged descendants ID [PARTNER_ID]` följer alla barnled från en person eller från parets gemensamma familjer. Lägg till `--partners` för att inkludera ättlingarnas registrerade partner. `--without-recorded-death` filtrerar resultatet efter genomgången av alla led, även de avlidnas. Varje person räknas en gång. Fältet `death_recorded` bygger på en dödshändelse i exporten. Ett falskt värde betyder att en sådan uppgift saknas.

För gästlistor, använd `--without-death-or-burial` för att utesluta personer med registrerad DEAT eller BURI. Personens JSON visar båda fälten `death_recorded` och `burial_recorded`. Avsaknad av uppgifter bekräftar inte att personen lever.

Anor och ättlingar kan filtreras med `--pedigree birth|adopted|foster|unspecified` (ange ett värde). Filtret gäller varje barn–familjelänk på vägen. Utan filter följs även ospecificerade band. Typen hämtas från FAMC/PEDI och gäller barnets relation till familjen. Redovisa `birth` som registrerad födelserelation.

Vid jämförelser, ange arkiv och person-ID för varje träff. ID:n gäller inom respektive export. Väg in föräldrar, partner, barn och datum innan du föreslår en dublett. Redovisa luckor som saknade uppgifter i exporten. För frågor om belägg kan användaren öppna personkortets källhänvisningar i Gedcompadre. Håll arkiv, bilder och Disgen-mappar skrivskyddade.

Använd `--json` för strukturerade svar. Med `ged compare --file BAS --other ANNAT --json` är riktningen från BAS till ANNAT. Räkna osäkra kandidater separat från personer utan träff. För tillkomna personer innehåller `connections` direkta familjeband och `nearest_connection.steps` en väg i ANNAT till en matchad person. En tom lista över direkta band kan alltså ha en indirekt väg. Fältstatusen `conflict` är en uppgift att granska.

Använd `relation FRÅN TILL` för en kortaste känd väg med en svensk relationsbeskrivning från den första personens perspektiv, `duplicates` för kandidatpar med underlag (par som Disgen markerat som olika personer, `_NODUP`, räknas i `marked_not_duplicates` och visas inte) och `check` för länkfel, ancykler och sammanhängande grupper. En väg via partner är en familjekoppling och kan gå utanför biologiska anor.

`merge-person BEHÅLL TA_BORT`, `add-person NAMN` och `import ID --other KÄLLA` visar föreslagna ändringar. För en import till en befintlig person används `--into ID` och vid behov `--fields BIRT,BAPM`. Ange målfamilj och roll när en ny person ska knytas till en familj. Med `--plan` kan förslaget sparas utanför originalmapparna. När användaren vill skapa en ändrad export, kör `apply PLAN --file BAS --out NY.zip` och ange samma `--other` vid import. Granska resultatet med `check` och berörda personers familjekort. Redovisa `fields_not_copied` (befintlig SEX/RESN behålls, RIN och CHAN förs inte över), `reused_records` (identiska källor och notiser återanvänds) samt mediefiler som `ged` varnar för att den inte kan kopiera.

## Exportera från Disgen med disged

Disgens egen GEDCOM-export tar bort radbrytningarna i notiser, byter ut tecken som č och ė mot `*` i ANSEL och hoppar över bland annat flaggor, ortregistret och familjer utan föräldrar. Om användaren har Disgen och vill ha en fullständigare export, kör det medföljande verktyget `disged`:

`disged DISGEN --out NAMN.gdz`

DISGEN kan vara en säkerhetskopia från Disgen (`DG2025_….zip`), Disgens datamapp (med `Data` och `DgPic`) eller filen `disgen.db`. Resultatet är en GEDZIP-fil med `gedcom.ged` i GEDCOM 7 och alla bilder och dokument som personerna hänvisar till. `disged` öppnar Disgens filer bara för läsning. Lägg utfilen utanför Disgen-mapparna och `data/`. Verktyget är byggt för databasen i Disgen 2025.

Person-ID:n blir desamma som i Disgens export (`I01`–`I09`, sedan `I10` …), så de kan jämföras direkt med `ged compare`. Familje-ID:n bygger på Disgens interna nummer och skiljer sig från Disgens export. Uppgifter som saknar motsvarighet i GEDCOM 7 står med egna taggar, som syns i `ged person ID --full --json`: `_FLAG` (flagga), `_PLACE` (plats i ortregistret), `_GROUP` (källgrupp), `_NODUP` (markerat som inte dublett) och `_TODO` (att-göra-lista). `PEDI FOSTER` anger fosterbarn. En källhänvisning utan källpost skrivs som `SOUR @VOID@` med texten i `PAGE`. `apply` skriver bara vanliga .zip-filer.
