# Gedcompadre

En svensk släktutforskare för macOS, Windows och Linux. Appen läser GEDCOM-filer lokalt. Sök på namn, årtal eller person-ID för att centrera personen i trädet. Trädet visar fokuspersonens partner och syskon samt alla registrerade släktled av anor och ättlingar. Halvsyskon, alltså barn i en förälders andra familjer, står längst till vänster i syskonraden med strecket från den gemensamma föräldern. Styvbarn, alltså partnerns barn från andra familjer, står till höger i barnraden med strecket från partnern. Partnern står alltid direkt intill fokuspersonen, och varje par har en egen linje som barnen hänger från. Menyn **Syskon** bestämmer hur långt ut i sidogrenarna trädet visar släktingar, och med **Inga syskon** visas bara fokuspersonen med partner, anor och ättlingar. Välj exempelvis **Sysslingar** för att även se kusiner, sysslingar och personerna som förbinder dem med fokuspersonen. Klicka på en person för att visa personkortet i sidopanelen. Dubbelklicka, eller klicka på **Fokusera** ovanför trädet, för att göra personen till fokusperson och följa dess gren. Kortet hamnar då mitt i trädet med en lagom inzoomning, även om personen redan var fokusperson. Med piltangenterna flyttar du markeringen till närmaste kort åt sidan eller i generationen ovanför eller nedanför, och Return fokuserar det markerade kortet. Syskonen behåller sin inbördes ordning. Fäder visas till vänster om mödrar. Män har gröna och kvinnor röda kort, och personer med en egen bild i exporten visar den som porträtt på kortet. **Anpassa zoom** anpassar zoomen till de synliga släktingarna. Sökningen omfattar hela arkivet. När du håller muspekaren över ett kort markeras vägen till fokuspersonen och övriga linjer tonas ned. Dra bakgrunden för att panorera och zooma med rullhjulet, en nypgest eller knapparna. Personkortet i sidopanelen visar livshändelser och länkar till syskon. Bakåt och Framåt följer din besökshistorik. Sökfältet ligger ovanför trädet. Under det fälls en lista med alla träffar ut. Klicka på en träff, eller stega med pil upp och pil ned och tryck Return, för att välja den och stänga listan. Klicka i sökfältet för att visa listan igen och Esc för att rensa sökningen. Cmd+F på Mac och Ctrl+F på Windows och Linux fokuserar sökfältet.

## Öppna ett släktarkiv

Klicka på **Öppna GEDCOM…** och välj din export, eller på **Öppna Disgen…** och välj Disgens datamapp (den som innehåller mapparna `Data` och `DgPic`). Med Öppna Disgen… läser appen Disgens databas direkt, med notisernas radbrytningar, bilder och dokument, och utan att något ändras i Disgen. En säkerhetskopia från Disgen (`DG2025_….zip`) kan du öppna med Öppna GEDCOM…. Med **Exportera…** sparar du det som är öppet från Disgen som en GEDCOM 7-fil (`.gdz`) med bilder och dokument, som andra program och Gedcompadre kan öppna. Export finns ännu inte för filer i GEDCOM 5.

- **Zipfil** – öppna exempelvis `Ged.zip` direkt i appen. Det är en vanlig zipfil med exakt en `.ged`-fil i UTF-8, ANSEL eller ANSI. UTF-8 rekommenderas, eftersom ANSEL och ANSI saknar en del tecken, till exempel litauiska č och ė. Bilder och ljud är valfria. Om `Släktträd.ged` hänvisar till `bilder/porträtt.jpg` lägger du mappen `bilder` bredvid GEDCOM-filen i arkivet och behåller bildens filnamn.
- **Fristående eller uppackad GEDCOM-fil** – välj `.ged`-filen. Behåll bilder och ljud på de relativa sökvägar som anges i exporten.

GEDCOM är standarden för själva släktuppgifterna. GEDCOM 7 beskriver också ett särskilt zipformat, GEDZIP (`.gdz`), där släktfilen heter `gedcom.ged` och ligger i arkivets rot. I en vanlig `.zip` som du öppnar med Gedcompadre kan släktfilen ha valfritt namn med ändelsen `.ged`. [FamilySearchs GEDCOM-specifikation](https://gedcom.io/specifications/FamilySearchGEDCOMv7.html#chapter-4-gedzip)

På personkortet kan du bläddra bland JPEG- och PNG-bilder och läsa bildtexter. WAV-filer listas under **Ljud** med en liten spelare där du kan spela, pausa, stoppa, gå tio sekunder bakåt och dra i reglaget för att spola. Dokument som pdf-, Word- och Excel-filer listas under **Dokument** och öppnas i datorns vanliga program när du klickar på dem. Med **Spara…** sparar du en kopia. Program och skript i ett arkiv öppnas aldrig. Familjebilder visas hos båda parterna. Versionsnumret, till exempel 1.11, står längst ned till vänster i fönstret och visas med `ged --version` och `disged --version`. Vid nästa start öppnas samma arkiv med den senast valda personen. Om du flyttar arkivet kan du välja det igen med **Öppna GEDCOM…**.

## Kör på Linux

Packa upp `Gedcompadre-Linux-x64.zip` och kör `./Gedcompadre` från den uppackade mappen. Versionen är byggd för x86-64 med Debian 12 som bas och stöder X11 och Wayland. Ljudet spelas upp via ALSA (paketet `libasound2` på Debian).

## Exportera från Disgen med disged

Disgens egen GEDCOM-export tar bort radbrytningarna i notiserna och skriver `*` i stället för tecken som č och ė i ANSEL. Den hoppar också över en del uppgifter, till exempel flaggor, platsregistret, att-göra-listan och familjer utan föräldrar. Kommandoradsverktyget `disged` läser i stället Disgens databas direkt och skriver en GEDZIP-fil (`.gdz`) med GEDCOM 7 och alla bilder och dokument som personerna hänvisar till. Gedcompadre och `ged` öppnar filen direkt.

Samma export gör du i appen med **Öppna Disgen…** och **Exportera…**. Från kommandoraden gör du först en säkerhetskopia i Disgen och kör sedan, i PowerShell på Windows:

```
.\disged.exe "DG2025_Min datamapp_20261119_1214.zip"
```

På Mac eller Linux skriver du `./disged` i stället. Du kan också ange Disgens datamapp (den som innehåller `Data` och `DgPic`) eller filen `disgen.db`. Filen skrivs i aktuell mapp, eller där du anger med `--out Släkt.gdz`. Disgens filer läses bara och ändras aldrig.

Allt som har en motsvarighet i GEDCOM 7 skrivs med standardtaggar. Resten, som flaggor, platsregistret, källgrupper och markeringar om att två personer inte är dubbletter, skrivs med egna taggar som beskrivs i [docs/disged.md](https://github.com/janne/gedcompadre/blob/main/docs/disged.md). `disged` är byggt för databasen i Disgen 2025.

## Tidslinje och källor

Personkortet visar exportens livshändelser i datumordning. Vigslar, skilsmässor och andra familjehändelser visas på båda parternas tidslinjer. Även inflyttningar, utflyttningar och yrken visas när de finns registrerade. Öppna **Textnotiser** för att läsa personens och familjens anteckningar. Under **Källhänvisningar** visas källtext eller källans titel tillsammans med eventuell sidhänvisning och citat.

## Använd Gedcompadre med ChatGPT

Med Codex i ChatGPTs datorapp kan du ställa frågor på svenska om ditt släktträd. Codex använder skillen för att välja rätt kommando och kör `ged` på din dator. Ett kostnadsfritt ChatGPT-konto räcker för lokal användning. [OpenAI:s guide till Codex med ChatGPT](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan)

1. Packa upp Gedcompadre-paketet för din dator i en egen mapp utanför Disgen. Kopiera din GEDCOM-export till samma mapp som `ged` (på Windows `ged.exe`). Om exporten är en zipfil kan du låta den vara packad.
2. Öppna din användarmapp och skapa undermapparna `.agents/skills` om de saknas. Kopiera sedan hela mappen `gedcompadre` från programpaketets `skills` dit. Kontrollera att filen nu ligger på `~/.agents/skills/gedcompadre/SKILL.md`, där `~` står för din användarmapp. På Windows kan du öppna användarmappen genom att skriva `%USERPROFILE%` i Utforskarens adressfält.
3. Öppna ChatGPTs datorapp och logga in. Välj **Codex** och starta en lokal session i mappen som innehåller `ged` och din export.

Prova följande fråga. Byt ut `Ged.zip` mot ditt filnamn.

> Hur många personer finns i släktarkivet Ged.zip?

Du kan sedan fråga vidare om samma arkiv. Byt ut namnen och person-ID:na i exemplen mot dem i din export.

- ”Finns Anna Lind i arkivet? Hon kan ha hetat Berg tidigare. Sök på båda efternamnen och visa vilken namnform som gav träffen.”
- ”Visa hela personkortet för I12. Vilka källor anges för födelsedatumet?”
- ”Hur är I12 och I34 släkt? Beskriv relationen i ord och visa varje led mellan dem.”
- ”Vilka är I12:s anor fyra generationer bakåt? Visa vilka föräldraband som är registrerade som födelse, adoption eller fosterrelation och vilka som är ospecificerade.”
- ”Lista alla som härstammar från paret I12 och I15. Ta med deras ättlingars partner och visa bara personer som saknar både döds- och begravningsuppgift.”
- ”Finns det möjliga dubletter i arkivet? Visa vilka uppgifter som talar för att två poster avser samma person.”

Ged läser arkivet lokalt. Uppgifterna som kommandot returnerar kan skickas till ChatGPT.

I en vanlig webbchatt kan du själv köra ett kommando och klistra in de rader du vill fråga om. Bifoga gärna `SKILL.md` som förklaring av kolumnerna.

## Kommandoradsverktyget ged

Med `ged` kan du söka efter personer, följa släktskap och jämföra GEDCOM-exporter. Du kan också granska möjliga dubletter och spara föreslagna ändringar i en ny export. Förvara ändringsförslag och nya exporter utanför Disgen-mapparna och `data/`.

Programmen är inte signerade med ett Apple-utvecklar-ID. Om macOS stoppar Gedcompadre eller `ged` första gången, öppna **Systeminställningar → Integritet och säkerhet** och välj **Öppna ändå**. Du kan också köra `xattr -dr com.apple.quarantine .` i den uppackade mappen. Gör det bara för ett paket som du har hämtat från projektets GitHub-sida.

Kör `./ged --help` i programpaketets mapp på Mac eller Linux, eller `.\ged.exe --help` i PowerShell, för att visa kommandon och argument. Assistentens instruktioner finns i `skills/gedcompadre/SKILL.md` i programpaketet.
