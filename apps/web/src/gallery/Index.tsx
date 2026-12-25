import type { GalleryViews } from "./gallery";
import { names, sizeOf } from "./names";

/** The list of all views, also in place of one that is not there. */
export function Index({ asked, views }: { asked: string; views: GalleryViews }) {
  const additions = Object.keys(views).filter((name) => views[name]?.addition);
  return (
    <main className="gallery">
      <h1>{asked || "ギャラリー"}</h1>
      <p>
        {asked ? "この名前の表示はありません。" : "Web クライアントの表示を、止まった状態で1つずつ開けます。"}
      </p>
      {Object.entries(names).map(([page, list]) => (
        <Group key={page} title={page} list={list} />
      ))}
      <Group title="デザインにない表示" list={additions} />
    </main>
  );
}

function Group({ title, list }: { title: string; list: string[] }) {
  return (
    <section>
      <h2>{title}</h2>
      <ul>
        {list.map((name) => {
          const { width, height } = sizeOf(name);
          return (
            <li key={name}>
              <a href={`/gallery/${name}`}>{name}</a>{" "}
              <small>
                {width} × {height}
              </small>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
