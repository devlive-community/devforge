import { create } from "./service.js";

export const routes = [{
  method: "POST",
  path: "/sessions",
  async handle(input) {
    const made = await create(input);
    return made.error ? { status: 422, body: made } : { status: 201, body: made };
  },
}];
