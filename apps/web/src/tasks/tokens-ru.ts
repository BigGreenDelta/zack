import type { Priority, Side } from "./model";

/** The Russian words of the composer's tokens and dates (`tokens.ts`). */
export const russianPriorities: Record<string, Priority> = {
  высокий: "high",
  высокая: "high",
  средний: "mid",
  средняя: "mid",
  низкий: "low",
  низкая: "low",
};
export const russianSides: Record<string, Side> = {
  продажи: "sales",
  маркетинг: "sales",
  продукт: "produkt",
};

/** "Письмо от понедельника", "Доброе утро": the date belongs to the words. */
export const russianNamesDate = /(^|\s)(от|с|со|за|из|доброе|добрый)$/iu;
/** "Слайды на завтра": what would dangle once the date is gone. */
export const russianNeedsDate =
  /(^|\s)(на|к|ко|до|в|во|и|или|для|после|перед|через|по)$/iu;
