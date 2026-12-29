import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import App from "./App";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "#/dashboard");
  sessionStorage.clear();
});

it("recovers from blocked tab storage without printing the exception", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response("{}", { status: 401 })));
  const read = vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => { throw new Error("synthetic detail"); });
  render(<App />);
  expect(await screen.findByRole("alert")).toHaveTextContent("Allow browser storage");
  expect(document.body).not.toHaveTextContent("synthetic detail");
  read.mockRestore();
  fireEvent.click(screen.getByText("Retry"));
  expect(await screen.findByText("Open a signed-in tab")).toBeVisible();
});

it("handles a storage write rejected after restoring the cookie", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => Response.json({ token: "synthetic" })));
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("synthetic detail"); });
  render(<App />);
  expect(await screen.findByRole("alert")).toHaveTextContent("Allow browser storage");
  expect(document.body).not.toHaveTextContent("synthetic detail");
});

it("shows a refused sign-in without exposing server output", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response("{}", { status: 403, statusText: "synthetic detail" })));
  render(<App />);
  expect(await screen.findByRole("alert")).toHaveTextContent("Sign-in was refused");
  expect(document.body).not.toHaveTextContent("synthetic detail");
  expect(screen.getByText("Retry")).toBeVisible();
});

it("offers a way back from a malformed encoded link", async () => {
  window.history.replaceState(null, "", "#/reports/%FF");
  vi.stubGlobal("fetch", vi.fn(async () => new Response("{}", { status: 401 })));
  render(<App />);
  expect(await screen.findByRole("alert")).toHaveTextContent("This link is broken");
  fireEvent.click(screen.getByText("Retry"));
  expect(window.location.hash).toBe("#/dashboard");
});
