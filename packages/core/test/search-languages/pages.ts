/**
 * An invented household's wiki in English, Russian and German, and what its
 * people would ask it. Nobody and nothing in here exists.
 */
export type Page = {
  slug: string;
  title: string;
  /** The summary on top of the page. */
  stand?: string;
  body: string;
  aliases?: string[];
  facts?: string[];
};

export const pages: Page[] = [
  // ---- English ----
  {
    slug: "tobias-fenwick",
    title: "Tobias Fenwick (Landlord)",
    stand:
      "Owner of the flat at Millrace Court. Lives abroad, answers mails within a day.",
    body: "Tobias bought the building in 2011 and lets three flats in it. He wants every repair in writing first.\n\n## Contact\n\nMail is best. In an emergency call the agency.",
    facts: ["Tobias agreed to replace the boiler before the winter."],
  },
  {
    slug: "marla-quist",
    title: "Marla Quist (Harbour & Pike)",
    stand:
      "Property manager for our flat at the letting agency Harbour & Pike.",
    body: "Marla took over from Denis in March. She books the inspections, twice a year, and sends the plumber.\n\n## Notes\n\nOffice hours are nine to five. Rent questions go to accounts, not to her.",
  },
  {
    slug: "tenancy-rules",
    title: "Tenancy Rules in Plain Words",
    stand: "What a tenant and a landlord may and may not do.",
    body: "The landlord has to give notice of a visit a day before. The landlord pays for the boiler and the roof. The tenant pays for what the tenant breaks.\n\nWho pays for the garden depends on the contract. A landlord cannot keep the deposit for normal wear. Our rights do not change when the flat is sold.",
  },
  {
    slug: "millrace-court",
    title: "Millrace Court 9 (Flat)",
    stand:
      "The flat we rent in Eastwick since May. Address: 9 Millrace Court, Eastwick.",
    body: "Two bedrooms, one bath, a balcony to the canal. Rent is due on the first.\n\n## Meters\n\nThe gas meter is under the stairs, the power meter in the hall.",
  },
  {
    slug: "casa-olmo",
    title: "Casa Olmo 3B (Flat)",
    stand: "Our own flat in Portugal, bought in 2019 for 148,000 euro.",
    body: "Notary, tax and agent came to another 11,200. The flat is on the third floor with a view of the river.\n\nCleaning costs 60 a visit. The neighbour Rui has a key.",
  },
  {
    slug: "family-dates",
    title: "Family Birthdays and Anniversaries",
    body: "- Nadia: 14 February 1988\n- Oskar: 3 July 1985\n- Grandma Ilse: 27 October 1941\n- Wedding day: 21 September 2013\n\nSend cards a week before.",
  },
  {
    slug: "pixel-and-biscuit",
    title: "Pixel and Biscuit",
    stand: "Our two cats, brother and sister, born in spring 2021.",
    body: "Pixel is grey and shy, Biscuit is orange and loud.\n\n## Weight\n\nPixel 4.3 kg, Biscuit 5.9 kg at the last check. Biscuit is on a diet.\n\n## Habits\n\nBoth sleep on the washing machine.",
  },
  {
    slug: "cheese-cats",
    title: "Is Cheese Safe for Cats?",
    stand:
      "A small cube now and then does no harm. Most adult cats do not digest milk sugar well.",
    body: "Hard cheese has less lactose than soft cheese. Salt is the larger problem.\n\nNever give blue cheese or anything with garlic or chives.",
  },
  {
    slug: "cat-food",
    title: "Cat Food Compared",
    stand: "Wet food beats dry food for our two. Brand Mirrow is the pick.",
    body: "The cats eat 200 g a day each. We tried six brands in a month. Cats that eat only dry food drink too little.\n\nMirrow costs 1.10 a can, Tavi 0.90, both without sugar.",
  },
  {
    slug: "nightpaw",
    title: "Nightpaw Clinic Eastwick",
    stand: "Emergency vet, open every night from seven until eight.",
    body: "Ring first, then come by the side door. A visit after midnight costs 240 before any treatment.\n\nOur normal vet is Dr Sorrel, days only.",
  },
  {
    slug: "dr-sorrel",
    title: "Dr Sorrel (Vet)",
    stand: "The regular vet of both cats, ten minutes by bike.",
    body: "Vaccinations every September. Open Monday to Friday. The vet knows that Biscuit bites.\n\nShe checks the teeth once a year.",
  },
  {
    slug: "corvid-kestrel",
    title: "Kestrel Touring 1.8",
    stand:
      "The family's car since June 2024, a blue estate with a tow bar. We drive it every day.",
    body: "Bought used with 41,000 km. Winter tyres are in the cellar.\n\n## Service\n\nNext service at 75,000 km. The garage is Brandt & Sons.",
    aliases: ["our car"],
  },
  {
    slug: "pinto-sprint",
    title: "Pinto Sprint 200 (old car)",
    stand: "Sold on 12 May 2024 to a student for 2,300.",
    body: "We had it for nine years. The clutch went twice. The papers of the sale are in the red folder.",
  },
  {
    slug: "car-insurance",
    title: "Car Insurance Offers",
    stand: "Compared five offers. Lindgard is cheapest with 412 a year.",
    body: "Fully comprehensive, 300 excess. The car is insured for two drivers. A third driver costs 80 more. Check again every November, before the contract renews.",
  },
  {
    slug: "filament-dryer",
    title: "Dryer Box for the 3D Printer",
    stand: "Dry nylon for eight hours at 70 degrees before printing.",
    body: "PLA needs four hours at 45. The box takes two spools. Wet filament pops and leaves strings.",
  },
  {
    slug: "router-setup",
    title: "Home Network",
    stand: "Router, two switches and three access points, all from one maker.",
    body: "The router restarts on Sunday at four. The guest network has its own password, on the card in the hall.\n\n## Slow internet\n\nUnplug the modem for a minute, then start the router again.",
  },
  {
    slug: "sourdough",
    title: "Sourdough Bread",
    stand: "The recipe that works in our oven.",
    body: "Bake 45 minutes at 230 degrees, the first 20 with the lid on. Feed the starter the evening before.\n\nFlour 500 g, water 350 g, salt 10 g.",
  },
  {
    slug: "boiler",
    title: "Boiler Vellmar C24",
    stand: "Gas boiler in the kitchen cupboard, from 2008.",
    body: "Pressure should be between 1 and 1.5 bar. If it drops, open the filling valve slowly.\n\nError F28 means no gas.",
  },
  // ---- Russian ----
  {
    slug: "zubnoy",
    title: "Стоматолог Рябинина",
    stand: "Наш зубной врач на улице Садовой, принимает по вторникам.",
    body: "Чистка раз в полгода. Записываться по телефону, сайт не работает.\n\nПломба в марте обошлась в 95 евро.",
  },
  {
    slug: "kvartira-babushki",
    title: "Квартира бабушки в Озёрске",
    stand: "Двухкомнатная квартира, адрес: Липовая улица, дом 7, квартира 12.",
    body: "Ключи у соседки Тамары. Счётчик воды меняли в прошлом году.\n\nБабушка хочет сдать квартиру летом.",
  },
  {
    slug: "dacha",
    title: "Дача в Сосновке",
    stand: "Купили в 2016 году за 1 250 000 рублей вместе с участком.",
    body: "Шесть соток, старый дом и новый колодец. Крышу перекрыли в 2020.\n\nЭлектричество отключают в грозу.",
  },
  {
    slug: "remont-kuhni",
    title: "Ремонт кухни",
    stand: "Мастер Геннадий закончит плитку к 15 марта.",
    body: "Смета 310 000 рублей, половина уже оплачена. Плитку выбрали серую, столешницу из дуба.\n\nНовый холодильник привезут после ремонта.",
  },
  {
    slug: "koshachya-allergiya",
    title: "Аллергия у кота Кузи",
    stand: "Кузе нельзя курицу: от неё он чешется.",
    body: "Ветеринар советует корм с ягнёнком или рыбой. Кот весит 6,2 кг, это много.\n\nСыр и молоко тоже лучше не давать.",
  },
  {
    slug: "rasteniya-koshki",
    title: "Какие растения опасны для кошек",
    stand: "Лилии ядовиты для кошек, даже пыльца.",
    body: "Опасны также диффенбахия, алоэ и тюльпаны. Безопасны хлорофитум и фиалки.\n\nЕсли кошка съела лист лилии, сразу к врачу.",
  },
  {
    slug: "dni-rozhdeniya",
    title: "Дни рождения родных",
    body: "- Дядя Витя: 9 мая 1959\n- Тётя Зоя: 30 ноября 1962\n- Племянница Лиза: 17 августа 2015\n\nЛизе дарим книги.",
  },
  {
    slug: "babushka-vera",
    title: "Бабушка Вера",
    stand: "Живёт в Озёрске, любит шахматы и сериалы.",
    body: "Таблетки от давления пьёт утром и вечером. Звонить после шести.\n\nВ больнице лежала в феврале.",
  },
  {
    slug: "borsch",
    title: "Борщ по-домашнему",
    stand: "Свёклу запекать отдельно, тогда цвет остаётся.",
    body: "Варить бульон два часа. Капусту класть в конце, на десять минут.\n\nУксуса чайная ложка, чеснок в самом конце.",
  },
  {
    slug: "zagranpasport",
    title: "Замена загранпаспорта",
    stand: "Паспорт Нади действует до 4 апреля 2027 года.",
    body: "Подавать документы за три месяца. Нужны две фотографии, старый паспорт и квитанция.\n\nПошлина 6 000 рублей.",
  },
  {
    slug: "sosed-arkadiy",
    title: "Аркадий (сосед сверху)",
    stand: "Залил нас в январе, ущерб оплатил сразу.",
    body: "Работает ночами, днём спит. У него есть дрель и лестница, даёт без вопросов.",
  },
  {
    slug: "velosiped",
    title: "Велосипед «Стриж 27»",
    stand: "Продали в октябре 2023 года соседу за 9 000 рублей.",
    body: "Катались на нём семь лет. Седло и фонарь остались в подвале.",
  },
  {
    slug: "poezdka-gruziya",
    title: "Поездка в Грузию",
    stand: "Летим 8 сентября, десять дней: Тбилиси и горы.",
    body: "Гостиница забронирована до 12 сентября, дальше едем на машине. Страховка куплена.\n\nВзять тёплые вещи: в горах ночью холодно.",
  },
  // ---- German ----
  {
    slug: "heizung-wartung",
    title: "Heizungswartung Werkstatt",
    stand: "Die Firma Kolbe wartet die Heizung jedes Jahr im Oktober.",
    body: "Letzte Wartung am 9. Oktober. Die Rechnung lag bei 180 Euro.\n\nDer Schlüssel zum Heizraum hängt im Büro.",
  },
  {
    slug: "steuerberaterin",
    title: "Frau Ohlsen (Steuerberaterin)",
    stand: "Macht seit 2020 unsere Steuererklärung.",
    body: "Unterlagen bis Ende März schicken. Sie rechnet nach Stunden ab.\n\nBelege nur als PDF.",
  },
  {
    slug: "kita-regenbogen",
    title: "Kita Regenbogen",
    stand: "Öffnet um sieben, schließt um halb fünf.",
    body: "In den Sommerferien drei Wochen geschlossen. Das Mittagessen kostet 4 Euro am Tag.\n\nAbholen dürfen nur eingetragene Personen.",
  },
  {
    slug: "waschmaschine",
    title: "Waschmaschine Norda W7",
    stand: "Garantie bis 2. Dezember 2028, Rechnung im Ordner Haushalt.",
    body: "Das Flusensieb alle zwei Monate reinigen. Fehler E18 heißt: Wasser läuft nicht ab.",
  },
  {
    slug: "garten-tomaten",
    title: "Tomaten im Garten",
    stand: "Die Sorte Rotkäppchen trägt am besten.",
    body: "Nach den Eisheiligen auspflanzen. Jeden Morgen gießen, nie über die Blätter.\n\nKaffeesatz hilft gegen Schnecken.",
  },
  {
    slug: "vermieter-werkstatt",
    title: "Mietvertrag der Werkstatt",
    stand: "Vermieterin ist Gerda Pohl. Die Miete beträgt 640 Euro im Monat.",
    body: "Kündigungsfrist sechs Monate. Untervermieten nur mit Erlaubnis.\n\nDie Kaution von 1.920 Euro liegt auf einem Sparbuch.",
  },
  // ---- File names, links and addresses ----
  {
    slug: "photo-server",
    title: "Photo Server",
    stand: "Runs on the small computer in the hall.",
    body: "Everything is set in docker-compose.yml, next to backup_photos.sh.\n\nThe maker's page is https://github.com/lumenshed/photo-frame/issues. If the log says null pointer, restart it.",
  },
  {
    slug: "fotoarchiv",
    title: "Фотоархив",
    stand: "Старые снимки семьи, отсканированы в 2022 году.",
    body: "Список лежит в файле опись-снимков.xlsx. Вопросы: archive@lumenshed.example.\n\nПустые строки в списке помечены словом null.",
  },
  {
    slug: "drucker",
    title: "Drucker im Büro",
    stand: "Druckt beidseitig, Papier liegt im Schrank.",
    body: "Der Treiber heißt papierfuchs-treiber_v3.zip. Hilfe gibt es bei hilfe@papierfuchs.example.\n\nSteht null auf der Anzeige, ist das Papier leer.",
  },
];

/** A question as somebody would type it, the same as keywords, and the page that answers. */
export type Case = {
  language: "en" | "ru" | "de";
  question: string;
  keywords: string;
  page: string;
  /** Kept aside: never looked at while the search was adjusted. */
  aside?: true;
};

export const cases: Case[] = [
  // ---- English ----
  {
    language: "en",
    question: "Who is our landlord?",
    keywords: "landlord",
    page: "tobias-fenwick",
  },
  {
    language: "en",
    question: "Who is the property manager at Harbour & Pike?",
    keywords: "property manager",
    page: "marla-quist",
  },
  {
    language: "en",
    question: "When is Nadia's birthday?",
    keywords: "Nadia birthday",
    page: "family-dates",
    aside: true,
  },
  {
    language: "en",
    question: "Which car do I drive now?",
    keywords: "our car",
    page: "corvid-kestrel",
  },
  {
    language: "en",
    question: "When did I sell my Pinto Sprint?",
    keywords: "Pinto Sprint sold",
    page: "pinto-sprint",
  },
  {
    language: "en",
    question: "What is the address of my rented flat in Eastwick?",
    keywords: "rented flat Eastwick",
    page: "millrace-court",
    aside: true,
  },
  {
    language: "en",
    question: "How much did I pay for the flat in Portugal?",
    keywords: "flat Portugal price",
    page: "casa-olmo",
  },
  {
    language: "en",
    question: "How much do Pixel and Biscuit weigh?",
    keywords: "Pixel Biscuit weight",
    page: "pixel-and-biscuit",
  },
  {
    language: "en",
    question: "Which vet is open at night?",
    keywords: "emergency vet",
    page: "nightpaw",
    aside: true,
  },
  {
    language: "en",
    question: "Can my cats eat cheese?",
    keywords: "cheese cats",
    page: "cheese-cats",
  },
  {
    language: "en",
    question: "How long do I have to dry nylon before I print with it?",
    keywords: "nylon drying",
    page: "filament-dryer",
  },
  {
    language: "en",
    question: "What should I do when the internet is slow?",
    keywords: "slow internet",
    page: "router-setup",
    aside: true,
  },
  {
    language: "en",
    question: "How hot does the oven have to be for the bread?",
    keywords: "bread oven temperature",
    page: "sourdough",
  },
  {
    language: "en",
    question: "What does the error F28 on the boiler mean?",
    keywords: "F28",
    page: "boiler",
  },
  {
    language: "en",
    question: "Who offers the cheapest insurance for our car?",
    keywords: "cheapest car insurance",
    page: "car-insurance",
    aside: true,
  },
  // ---- Russian ----
  {
    language: "ru",
    question: "Кто наш зубной врач?",
    keywords: "зубной врач",
    page: "zubnoy",
  },
  {
    language: "ru",
    question: "Какой адрес у квартиры бабушки?",
    keywords: "адрес бабушкиной квартиры",
    page: "kvartira-babushki",
  },
  {
    language: "ru",
    question: "Сколько мы заплатили за дачу?",
    keywords: "дача цена",
    page: "dacha",
    aside: true,
  },
  {
    language: "ru",
    question: "Когда закончат ремонт на кухне?",
    keywords: "ремонт кухня",
    page: "remont-kuhni",
  },
  {
    language: "ru",
    question: "Можно ли коту Кузе есть курицу?",
    keywords: "кот курица аллергия",
    page: "koshachya-allergiya",
  },
  {
    language: "ru",
    question: "Какие цветы ядовиты для моих кошек?",
    keywords: "ядовитые растения кошки",
    page: "rasteniya-koshki",
    aside: true,
  },
  {
    language: "ru",
    question: "Когда день рождения у тёти Зои?",
    keywords: "тетя Зоя день рождения",
    page: "dni-rozhdeniya",
  },
  {
    language: "ru",
    question: "Какие таблетки пьёт бабушка Вера?",
    keywords: "таблетки бабушка",
    page: "babushka-vera",
  },
  {
    language: "ru",
    question: "Сколько времени варить бульон для борща?",
    keywords: "борщ бульон",
    page: "borsch",
    aside: true,
  },
  {
    language: "ru",
    question: "До какого числа действует Надин загранпаспорт?",
    keywords: "загранпаспорт срок",
    page: "zagranpasport",
  },
  {
    language: "ru",
    question: "У кого из соседей можно взять дрель?",
    keywords: "дрель сосед",
    page: "sosed-arkadiy",
  },
  {
    language: "ru",
    question: "За сколько мы продали велосипед?",
    keywords: "велосипед продажа",
    page: "velosiped",
    aside: true,
  },
  {
    language: "ru",
    question: "Какого числа мы летим в Грузию?",
    keywords: "Грузия вылет",
    page: "poezdka-gruziya",
  },
  // Words alone cannot answer this one: the page is in English.
  {
    language: "ru",
    question: "Какая у нас сейчас машина?",
    keywords: "наша машина",
    page: "corvid-kestrel",
  },
  // The name is the same in both languages.
  {
    language: "ru",
    question: "Сколько весят Pixel и Biscuit?",
    keywords: "Pixel Biscuit вес",
    page: "pixel-and-biscuit",
    aside: true,
  },
  // ---- German ----
  {
    language: "de",
    question: "Wer wartet unsere Heizung?",
    keywords: "Heizung Wartung",
    page: "heizung-wartung",
  },
  {
    language: "de",
    question:
      "Bis wann muss ich die Unterlagen an die Steuerberaterin schicken?",
    keywords: "Steuerberaterin Unterlagen",
    page: "steuerberaterin",
  },
  {
    language: "de",
    question: "Wann macht die Kita morgens auf?",
    keywords: "Kita Öffnungszeiten",
    page: "kita-regenbogen",
    aside: true,
  },
  {
    language: "de",
    question: "Wie lange haben wir noch Garantie auf die Waschmaschine?",
    keywords: "Garantie Waschmaschine",
    page: "waschmaschine",
  },
  {
    language: "de",
    question: "Wie hoch ist die Miete für die Werkstatt?",
    keywords: "Miete Werkstatt",
    page: "vermieter-werkstatt",
  },
  {
    language: "de",
    question: "Was hilft gegen Schnecken im Garten?",
    keywords: "Schnecken",
    page: "garten-tomaten",
    aside: true,
  },
  // ---- File names, links and addresses ----
  {
    language: "en",
    question: "Which compose file starts the photos?",
    keywords: "docker compose",
    page: "photo-server",
  },
  {
    language: "en",
    question: "What do I do about a null pointer?",
    keywords: "null pointer",
    page: "photo-server",
    aside: true,
  },
  {
    language: "en",
    question: "Where on github is the photo frame?",
    keywords: "github lumenshed",
    page: "photo-server",
  },
  {
    language: "ru",
    question: "Где лежит опись снимков?",
    keywords: "опись xlsx",
    page: "fotoarchiv",
  },
  {
    language: "ru",
    question: "Что значит null в списке снимков?",
    keywords: "null снимки",
    page: "fotoarchiv",
    aside: true,
  },
  {
    language: "de",
    question: "Wie heißt der Treiber von papierfuchs?",
    keywords: "papierfuchs treiber",
    page: "drucker",
  },
  {
    language: "de",
    question: "Warum zeigt der Drucker null an?",
    keywords: "null Anzeige",
    page: "drucker",
    aside: true,
  },
];
