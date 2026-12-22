import { opQuery } from "../lib/api";
import { type AlleSearch, toTaskFilter } from "../views/filters";

/** A project's open tasks, its sub-projects' included. */
export const projectTasksQuery = (slug: string, filters: AlleSearch = {}) =>
  opQuery("task.list", {
    ...toTaskFilter(filters),
    project: slug,
    subprojects: true,
    limit: 500,
  });
