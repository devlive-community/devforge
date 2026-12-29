import { createServer } from "node:http";
import { routes as orders } from "./orders/routes.js";
import { routes as invoices } from "./invoices/routes.js";
import { routes as sessions } from "./sessions/routes.js";
import { routes as exports } from "./exports/routes.js";

const all = [...orders, ...invoices, ...sessions, ...exports];

createServer(async (request, response) => {
  const route = all.find((one) => one.method === request.method && one.path === request.url);
  if (!route) return response.writeHead(404).end();
  const chunks = [];
  for await (const chunk of request) chunks.push(chunk);
  const { status, body } = await route.handle(JSON.parse(Buffer.concat(chunks) || "{}"));
  response.writeHead(status).end(JSON.stringify(body));
}).listen(8080);
