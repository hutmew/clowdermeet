// What the pages for registering and for a forgotten password have in common.
import type { ReactNode } from "react";
import { codeText, contactLine, loginText } from "../../logic/messages";
import { CodeForm, type CodeState } from "../parts/CodeForm";
import { HomeLink } from "../parts/HomeLink";
import { Icon, type IconName } from "../parts/Icon";
import { Landing } from "../parts/Landing";
import { Message } from "../parts/Message";
import { Outside } from "../parts/Outside";
import { Sentences } from "../parts/Sentences";

/** Who has come to one of the two. */
export type Visitor = {
  /** The page to which they wanted. It shows the login form for as long as nobody is logged in. */
  next: string;
  /** The name of the account whose login the new one replaces. Null if nobody is logged in. */
  loggedInAs: string | null;
};

type PageProps = Visitor & { icon: IconName; title: string; text: string; children: ReactNode };

/** The page around the form of one step. */
export function ProofPage({ next, loggedInAs, icon, title, text, children }: PageProps) {
  const isStranger = loggedInAs === null;
  const login = (
    <a href={next} className="row sm">
      <Icon name="users" />
      ログイン
    </a>
  );
  return (
    <Outside beside={isStranger ? login : <HomeLink className="row sm" />}>
      <Landing
        icon={icon}
        eyebrow="アカウント"
        title={title}
        text={
          <>
            <Sentences>{text}</Sentences>
            {!isStranger && (
              <span className="also">
                <Sentences>{loginText.willBeReplaced(loggedInAs)}</Sentences>
              </span>
            )}
          </>
        }
      >
        {children}
      </Landing>
    </Outside>
  );
}

type CodeProps = Visitor & {
  icon: IconName;
  /** Where the code is, with the address. */
  text: string;
  /** From `useCode`. */
  code: CodeState;
  onOtherAddress: () => void;
};

/** The second step. */
export function CodeView({ code, onOtherAddress, ...page }: CodeProps) {
  return (
    <ProofPage title={codeText.title} {...page}>
      <CodeForm
        className="fields"
        confirm={codeText.next}
        other={{ label: codeText.otherAddress, onSelect: onOtherAddress }}
        {...code}
      />
    </ProofPage>
  );
}

type NoWayProps = Visitor & {
  icon: IconName;
  title: string;
  text: string;
  /** Whom to ask, if the server says so. */
  contact: string | null;
};

/** In place of the first step, where that would lead nowhere. */
export function NoWayView({ next, loggedInAs, icon, title, text, contact }: NoWayProps) {
  return (
    <Message icon={icon} title={title} text={<Sentences>{text}</Sentences>}>
      {contact !== null && <p>{contactLine(contact)}</p>}
      {loggedInAs === null ? (
        <a href={next} className="btn primary">
          ログイン
        </a>
      ) : (
        <HomeLink className="btn primary" />
      )}
    </Message>
  );
}
