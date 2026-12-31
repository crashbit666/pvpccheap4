# Pla de PVPC Cheap

Objectiu: passar d'una eina personal a un producte que qualsevol pugui fer
servir i que es pugui vendre. Ordenat per prioritat. Marca `[x]` el que estigui
fet i afegeix la data.

## 1. Confiança: abans de tenir clients

- [x] Credencials dels proveïdors xifrades a la base de dades (AES-256-GCM,
      `CREDENTIALS_KEY`). *Fet 21/10/2026.*
- [x] Canviar la contrasenya des de l'app. *Fet 21/10/2026.*
- [x] Esborrar el compte des de l'app (ho exigeix Google Play); apaga abans
      els endolls que una regla tingui encesos. *Fet 21/10/2026.*
- [x] Contrasenyes de 8 caràcters com a mínim. *Fet 21/10/2026.*
- [x] Avisos quan un endoll no s'ha pogut encendre/apagar després dels
      reintents: targeta a Dispositius i notificació (WorkManager, 15 min).
      *Fet 21/10/2026.*
- [ ] Desar la `CREDENTIALS_KEY` fora del servidor (gestor de contrasenyes).
- [x] Recuperar la contrasenya per correu: correu al registre i al compte,
      verificat amb un enllaç; «Has oblidat la contrasenya?» envia un enllaç
      (1 h, un sol ús) a `/restablir-contrasenya`, que tanca totes les
      sessions. Correus amb Brevo. *Fet 22/10/2026.*
- [x] Correus activats: domini `crashbit.cat` a Brevo, remitent
      `no-reply@crashbit.cat`, clau d'API restringida a correu transaccional.
      *Fet 22/10/2026.*
- [x] La clau d'API de Brevo caduca si passa 90 dies sense fer-se servir:
      el cron la fa servir cada dilluns (i en arrencar) i avisa si falla.
      *Fet 22/10/2026.*
- [ ] Monitoratge del servidor amb alertes (parlar-ne amb qui gestiona el VPS
      compartit, per si ja n'hi ha).
- [x] Política de privacitat, condicions i pàgina d'esborrar el compte
      (`/privacitat`, `/condicions`, `/esborrar-compte`), enllaçades des del
      registre i del compte. *Fet 22/10/2026.*
- [x] Posar-hi el nom del titular i el correu de contacte (`CONTACT_EMAIL` al
      `servidor/.env`) i fer-les revisar abans de publicar.
      *Correu fet 23/10/2026: pvpccheap.dev@gmail.com; falta el nom del titular.*
- [x] Invalidar les sessions antigues quan es canvia la contrasenya
      (`users.token_version` dins el JWT). *Fet 21/10/2026.*
- [ ] Risc: l'API del núvol de Meross no és oficial; pot canviar o tallar-se.
      - [x] Detectar-ho: cada 10 min el cron mira si totes les accions amb
        Meross de les últimes 3 h han fallat (3 fallades com a mínim; amb
        diversos comptes, n'han de fallar 2). Llavors envia un correu a
        `ADMIN_EMAIL` (o `CONTACT_EMAIL`), un cop al dia mentre duri i un
        quan torni. *Fet 24/10/2026.*
      - [x] Que l'usuari no es quedi penjat: l'app mostra «Meross no respon» a
        Dispositius amb la sortida oficial (endolls a Home Assistant per
        Matter o HomeKit, i Home Assistant aquí), i el formulari de Meross ho
        explica abans de connectar-lo (`/api/integrations/status`).
        *Fet 24/10/2026.*
      - [ ] La solució de fons és una via oficial: demanar a Meross accés a
        la seva API de núvol amb OAuth (Homey diu que Meross els en dona
        l'API i la documentació). Ho ha de demanar el titular.
      - [ ] Alternativa oficial sense Meross: SmartThings (API pública amb
        OAuth; Meross s'hi integra oficialment) o Matter (punt 3).
- [x] Revisió general de l'app i del servidor (31/12/2026, versió 1.8).
      **Servidor:** tancat un forat a Meross (un usuari podia fer que el
      servidor demanés adreces internes: ara només s'accepten el correu i la
      contrasenya, els servidors coneguts de Meross i sense redireccions);
      temps límit a totes les crides externes; límit d'intents a l'inici de
      sessió, registre, restabliment, codis d'invitació i sincronització de
      preus (`services/rate_limit.rs`, en memòria); una fallada de la base
      de dades respon 503 i no 401 (l'app ja no tanca la sessió); les regles
      d'un sol cop apaguen l'endoll en acabar; l'apagada a mitjanit també
      es fa els dies sense hores; reintents durant 30 minuts (1, 1, 2, 3, 5,
      8 i 10 min); índex únic als dispositius; `/health` i comprovació de
      salut del contenidor; el registre d'accessos no desa els tokens.
      **App:** colors propis (ja no els del sistema), errors visibles amb
      «Torna-ho a provar» en lloc de llistes buides, avís de sessió
      caducada, pròxima execució a cada regla, estalvi del mes passat i de
      l'any, notificació diària de les hores barates de demà, Ajuda, guia
      de primers passos, endolls que no responen i giny de pantalla d'inici.
      **Pendent d'aquella revisió:** correu de suport a l'Ajuda (no n'hi ha
      cap de definit), comprovació de salut del cron, límit de la IA en
      memòria, `update_rule` sense transacció, i les hores segons el
      rellotge del mòbil i no la zona de la casa.

## 2. Intel·ligència: el que el fa diferent

- [x] **Estalvi estimat**: «aquest mes has estalviat X €» respecte del preu
      mitjà del dia, amb la potència que indica l'usuari (valors típics per
      tipus d'aparell). *Fet 21/10/2026.*
- [x] **Estalvi mesurat**: cada 5 minuts es llegeix la potència dels endolls
      encesos que la mesuren i l'estalvi fa servir aquest consum (si no, la
      potència indicada). *Fet 22/10/2026.*
- [x] Apagar quan l'aparell ha acabat: opció «Apagar quan hagi acabat» a la
      regla (només endolls que mesuren); dues lectures baixes seguides →
      s'apaga i les hores que quedaven de la franja queden «Ja havia acabat».
      *Fet 22/10/2026.*
- [x] Aprendre quantes hores necessita cada aparell: amb les lectures dels
      últims 30 dies es compta quant consumeix fins que acaba (80 % de les
      últimes 10 vegades, n'hi calen 3) i el formulari de la regla ho proposa
      («Posa'n N h»). Els aparells amb termòstat no reben proposta.
      *Fet 22/10/2026.*
- [x] **Objectius en lloc d'hores**: regla «Llest abans d'una hora» (N hores
      més barates entre l'hora d'inici i l'hora límit). *Fet 21/10/2026.*
- [x] Objectius d'un sol cop: opció «Només un cop» a la regla (`once`). El
      servidor hi fixa la data de la propera franja (`once_date`), només en
      programa aquella i després la desactiva (no l'esborra, per l'estalvi).
      La IA l'activa amb «només aquesta nit». *Fet 22/10/2026.*
- [x] **Regles en llenguatge natural amb IA** (opció de pagament): «Escriu-la
      amb paraules» al formulari; l'API de Claude proposa la regla
      (`POST /api/rules/draft`), es valida com una de feta a mà i omple el
      formulari, sense desar res. 30 propostes al dia. *Fet 22/10/2026.*
      Cal posar `ANTHROPIC_API_KEY` al `servidor/.env` per activar-la.
- [ ] **Només si hi ha algú a casa**: opció a cada regla (`only_home`). Cada
      mòbil afegit a Compte vigila un cercle de 150 m al voltant de casa
      (geofence d'Android) i només diu «a casa» o «fora» (`/api/presence`).
      Quan tots són fora, el cron apaga en un minut el que la regla tenia
      encès i la deixa en pausa (estat `away`); si algú torna dins la mateixa
      hora, la reprèn. Sense mòbils afegits, la regla funciona sempre.
      Cada regla tria si es pausa de seguida o quan fa 12, 24 o 48 h que no hi
      ha ningú (`away_hours`): la caldera només s'atura per vacances.
      *Codi fet 29/12/2026 (app 1.5).* Falta: desplegar, provar-ho amb el mòbil
      i, a Google Play, la declaració d'ubicació en segon pla (amb vídeo) i la
      secció de seguretat de les dades.
      *App 1.6 (30/12/2026):* Compte avisa si Android restringeix la bateria
      de l'app o la pot adormir per falta d'ús, i si un mòbil fa 24 h que no
      dona senyals (`silent`).
- [ ] **Cases compartides** (app 1.7): cada casa té els seus dispositius,
      regles, mòbils, zona i tarifa; un usuari en pot tenir fins a 5 i
      convidar-hi gent amb un codi (48 h, un sol ús). Els convidats fan servir
      dispositius i regles; els comptes dels fabricants, la tarifa, els membres
      i la subscripció són del propietari, i el seu prèmium val per a tota la
      casa. L'app diu de quina casa parla amb la capçalera `X-Home-Id`; sense
      ella (versions anteriors) és la primera casa pròpia.
      *Codi fet i servidor desplegat 30/12/2026.* Falta: provar-ho amb dos
      mòbils.
- [ ] **Avisos de sortida i arribada a l'instant** (app 1.7): fins a la 1.6
      l'avís es quedava en una cua que s'atura amb el mòbil adormit. El retard
      de gairebé 4 h del 31/12 va ser perquè, a més, l'app tenia les dades en
      segon pla desactivades: sense Wi-Fi no podia enviar res. Ara l'app avisa
      de tot el que ho pot impedir (dades, bateria i permisos per falta d'ús). Ara s'envia en detectar el canvi i cada hora es
      comprova la posició. El punt de casa es veu i es mou en un mapa
      (MapLibre GL JS dins un WebView, sense codi natiu, i OpenFreeMap). Falta: provar-ho tota una nit fora de casa.
- [ ] **Menú de Compte** ordenat en pàgines (app 1.7): casa, compte i app.
      *Codi fet 30/12/2026.*
- [x] **Gràfics per dispositiu**: botó de gràfics a cada dispositiu; per a
      cada dia (enrere fins a 400 dies, endavant fins a demà) mostra el
      resum (hores enceses, kWh, cost, preu mitjà pagat respecte del dia,
      estalvi), el preu de cada hora pintat segons el que va fer la regla
      (encès, previst, ha fallat, ja havia acabat, apagat), la potència
      mesurada amb la franja de les hores enceses, el cost de cada hora i
      les ordres de les regles agrupades per franges
      (`GET /api/devices/{id}/history?date=`). Gratuït. *Fet 30/11/2026, versió 1.4.*
- [ ] Temps i temperatura per a la calefacció (previsió, termòstat).
- [ ] No passar de la potència contractada en tenir diversos aparells encesos.
- [ ] Plaques solars: aprofitar l'excedent abans que la xarxa.
- [ ] Previsió de preus més enllà de demà per a càrregues de diversos dies.

## 3. Arribar a tothom

- [x] Integració amb **Home Assistant** per Internet (API REST i token de
      llarga durada): qualsevol switch/light/input_boolean, i el consum del
      sensor de potència del mateix dispositiu. Només serveix si l'HA és
      accessible des d'Internet (Nabu Casa, domini propi, túnel); les adreces
      privades es rebutgen. *Fet 22/10/2026.*
- [ ] **A valorar**: integració HACS que corre dins de Home Assistant i
      descarrega la programació del servidor (connexió de sortida, no cal
      exposar l'HA). Si el servidor cau, els dispositius continuen. Cal:
      endpoints de programació i d'estat/consum al backend, la integració en
      Python i provar-la amb un HA en contenidor. Lliga amb el punt 4.
- [x] **Shelly** pel núvol, només amb l'API v2 (la v1 és obsoleta): servidor
      i «Authorization cloud key» de l'app, i l'ID de cada dispositiu (el v2
      no té cap crida per llistar-los). Gen1 i Gen2+, interruptors i llums,
      consum si l'endoll el mesura. Una crida per segon i clau. *Codi fet
      23/10/2026; falta provar-lo amb un compte real i publicar l'app.*
- [ ] Shelly **Integrator API**: la via oficial per a serveis com aquest.
      L'usuari tria a la web de Shelly quins dispositius comparteix (sense
      copiar claus ni ID) i rebem els estats per WebSocket. Cal demanar una
      llicència d'integrador a Shelly (support@shelly.cloud).
- [ ] **Tuya / Smart Life** (API oficial).
- [ ] **Matter** (el titular el vol afegir): l'estàndard que fan servir els
      endolls nous de Meross, Shelly, TP-Link, Eve… El control és local, per
      tant cal alguna cosa a casa que parli Matter i rebi la programació del
      servidor: Home Assistant (Matter Server, ja integrat amb HA), la
      integració HACS d'aquí dalt o un petit hub propi. Lliga amb «Calcular
      al núvol, executar a prop dels endolls» (punt 4) i treu la dependència
      de núvols no oficials com el de Meross.
- [x] Zones: Península, Canàries, Balears, Ceuta i Melilla. Preus desats per zona,
      zona triada al compte; regles, estalvi i API de preus fan servir la de
      l'usuari. *Fet 22/10/2026.*
- [x] Canàries. L'ESIOS (geo_id 8742) dona els mateixos preus que la
      Península amb la mateixa etiqueta horària, i el PVPC s'aplica per
      **hora local**: es desen una hora més tard en hora de Madrid. Cada zona
      té la seva hora (`zones.rs`): la base de dades i el motor continuen en
      hora de Madrid, i les franges de les regles, els dies, l'API i l'app
      van en l'hora de l'usuari. Funciona perquè totes les zones canvien
      l'hora al mateix instant (regla de la UE), i hi ha una prova que ho
      comprova. *Fet 24/10/2026 (versió 1.3).*
- [x] Tarifes indexades del mercat lliure: preu del mercat diari (ESIOS 600,
      quarts d'hora) + peatges i càrrecs de cada hora (fitxer del PVPC de
      REE, sense token: segueixen punta/pla/vall, caps de setmana i festius
      i REE els actualitza quan canvien) + el marge de la comercialitzadora,
      que l'usuari escriu. Al compte: «Tarifa» → PVPC o indexada.
      *Fet 24/10/2026 (versió 1.3).*
- [x] Europa amb ENTSO-E (document A44): 16 països de l'euro (PT, FR,
      DE-LU, AT, BE, NL, IE, FI, EE, LV, LT, SK, SI, HR, GR, BG), preu del
      mercat més el marge. L'app només mostra els que tenen preus.
      *Codi fet 24/10/2026; cal un token (`ENTSOE_TOKEN` al `servidor/.env`):
      compte a transparency.entsoe.eu i correu a transparency@entsoe.eu amb
      l'assumpte «Restful API access». Ho ha de fer el titular.*
      Falta: preus en moneda local fora de l'euro (SE, NO, DK, PL…) i els
      costos de xarxa que varien per hora en alguns països.
- [x] Franges de 15 minuts: cada preu desa la seva durada (`prices.minutes`).
      El mercat diari ja és quarthorari (des de l'1/10/2025) i es desa així;
      el PVPC continua sent horari (24 preus el 23/10/2026). Les regles
      encenen per hores: les franges curtes es fan mitjana dins l'hora i una
      hora només compta si la tenen sencera. *Fet 24/10/2026.*
- [x] Preus reals, amb impostos (a Espanya): impost elèctric i IVA, IGIC o
      IPSI segons la zona (`services/bill.rs`). Pantalla «Com funciona la
      factura»: cada hora per parts (energia, peatges i càrrecs, marge,
      impostos), punta/pla/vall, impostos i la part fixa segons la potència
      contractada (`homes.power_kw`). Comprovat amb una factura real del
      PVPC de novembre de 2026. *Fet 31/12/2026 (versió 1.8).*
      **Cada gener** (i quan surti una ordre nova) cal afegir a `REGULATED`
      els peatges i càrrecs de potència de l'any, del BOE. Pendent: el
      finançament del bo social de 2027 (encara no publicat; hi ha el de
      2026) i confirmar l'IPSI de Ceuta amb la seva ordenança (1 %, com
      Melilla).
      L'energia es reparteix en mercat i altres costos (fitxer del PVPC de
      REE: sèries `pvpcmarket-` i `system-`), i les tarifes indexades sumen
      els serveis d'ajust i els pagaments per capacitat de cada hora.
      Bo social (només PVPC): la casa diu si en té, el tipus de llar i el
      consum anual de la factura; el descompte s'aplica a la part fixa i a
      l'energia fins al límit, abans d'impostos. Els percentatges tenen
      data: 42,5 % i 57,5 % fins al 31/1/2027, 35 % i 50 % després
      (`Social::rate`); **cal revisar-los si es prorroguen**.
- [ ] Si la factura passa a quarts d'hora (PVPC o indexades), programar i
      executar per quarts: `scheduled_executions` per franja i el cron cada
      15 min.
- [x] Idiomes: anglès per defecte, català i castellà (app amb `strings.xml`,
      correus, pàgines legals, respostes de la IA i fitxa de Google Play).
      El servidor tria l'idioma per `Accept-Language` o `?lang=`.
      *Fet 23/10/2026 (versió 1.1); falta la captura de la IA en es/en.*
- [ ] App per a iPhone (Kotlin/Compose Multiplatform) o versió web.

## 4. Escalar a molts clients

- [ ] **Calcular al núvol, executar a prop dels endolls**: el servidor envia
      la programació del dia a Home Assistant, a un hub o a l'endoll (Shelly
      admet horaris propis). Si el servidor cau, els endolls continuen.
- [x] Una connexió MQTT persistent per compte de Meross, compartida per totes
      les tasques del cron i pel backend; es tanca després de 70 min sense ús.
      *Fet 22/10/2026.*
- [ ] Cua de treballs amb diversos treballadors. La base hi és: cada execució
      es reserva (`executing`) abans de fer-la.
- [x] Preus descarregats un sol cop per a tots els clients.

## 5. Negoci

- [x] Model de negoci: l'app costa 1 € a Google Play i inclou 4 regles; el
      pla prèmium (1 €/mes o 10 €/any) dona regles il·limitades i regles amb
      paraules. Subscripció «premium» amb els plans base «mensual» i «anual»,
      verificada pel servidor amb l'API de Google Play (`/api/billing/google`)
      i revisada cada nit. `users.is_premium` queda per concedir-lo a mà.
      *Codi fet 22/10/2026.*
- [x] Play Console (ho ha de fer el titular): *fet 23/10/2026. Compra,
      renovació i cancel·lació provades amb la llicència de proves.
      Notificacions en temps real (Pub/Sub `play-notificacions` → `/api/billing/
      google/notifications?token=…`) i revisió cada 5 min com a xarxa.*
      1. Compte de desenvolupador (25 $) i perfil de pagaments per vendre.
         Els comptes personals nous necessiten una prova tancada amb 12
         persones durant 14 dies abans de publicar.
      2. Crear l'app (`com.crashbit.pvpccheap4`) com a app de pagament, 1 €.
      3. Pujar un AAB signat a «Prova interna» (`bundleProdRelease`).
      4. Subscripció `premium`: plans base `mensual` (1 mes, 1 €) i `anual`
         (1 any, 10 €), amb renovació automàtica, i activar-los.
      5. Google Cloud: activar la «Google Play Android Developer API», crear
         un compte de servei i una clau JSON. A la Play Console, convidar-lo
         amb permís per veure dades financeres i gestionar comandes i
         subscripcions.
      6. `GOOGLE_PLAY_SERVICE_ACCOUNT=$(base64 -w0 clau.json)` al
         `servidor/.env`.
      7. Afegir el teu Gmail a «Proves de llicència» per provar compres sense
         pagar.
- [ ] Socis: comercialitzadores amb tarifa indexada, instal·ladors solars,
      pack amb endoll preconfigurat.
- [ ] Prova tancada (canal Alpha), preparada 23/10/2026: Espanya, llista
      «Familia», suggeriments a pvpccheap.dev@gmail.com, versió 2 (1.1) desada.
      Aprovada 23/10/2026: canal Alpha actiu amb la 1.1; la 1.2 (Shelly,
      entrar amb el correu, versió al compte, R8) enviada a revisió.
      Falta: afegir els 12 correus a la llista i passar l'enllaç d'inscripció
      als provadors. 14 dies amb 12 inscrits.
      La 1.3 (Canàries, tarifa indexada, Europa, avís de Meross) és la
      següent.
      La 1.4 (gràfics per dispositiu) enviada a revisió el 30/11/2026.
      La versió de proves (`debug`) es diu «PVPC proves» i té la icona
      taronja, per no confondre-la amb la de Google Play.
- [ ] Publicar a Google Play (fitxa, privacitat, esborrat de compte ✓).

## Ordre proposat

1. Acabar el punt 1: recuperació per correu, monitoratge.
2. ~~Estalvi mesurat i visible.~~ Fet.
3. Home Assistant i Shelly, amb execució local.
4. Regles amb objectiu i en llenguatge natural.
